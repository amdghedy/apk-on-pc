package com.runapkapponpc.helper;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.Service;
import android.content.Intent;
import android.graphics.Bitmap;
import android.graphics.PixelFormat;
import android.hardware.display.DisplayManager;
import android.hardware.display.VirtualDisplay;
import android.media.Image;
import android.media.ImageReader;
import android.media.MediaCodec;
import android.media.MediaCodecInfo;
import android.media.MediaCodecList;
import android.media.MediaFormat;
import android.os.Build;
import android.os.IBinder;
import android.util.Log;
import android.view.Display;
import android.view.Surface;

import java.io.BufferedReader;
import java.io.ByteArrayOutputStream;
import java.io.DataOutputStream;
import java.io.IOException;
import java.io.InputStreamReader;
import java.io.OutputStream;
import java.net.InetAddress;
import java.net.InetSocketAddress;
import java.net.ServerSocket;
import java.net.Socket;
import java.nio.ByteBuffer;
import java.util.LinkedHashMap;
import java.util.Map;

/**
 * Owns one private virtual display per app and serves its frames.
 *
 * Two capture paths per display:
 *   - H.264: the display renders straight into a MediaCodec input Surface, so there is no
 *     copy and no software encoding. This is the default path.
 *   - JPEG: an ImageReader surface, encoded in software. Fallback when no AVC encoder exists.
 *
 * No MediaProjection, no signature permission, no root: the display is ours, so the Surface it
 * renders into is ours. Launching apps onto the display is the host's job
 * ("adb shell am start --display N") because an ordinary app is refused by the
 * allowEmbedded gate in ActivityStarter.
 */
public class HelperService extends Service {

    public static final String VERSION = "0.2.0";
    public static final int PORT = 27183;

    private static final String TAG = "APKPCHelper";
    private static final String CHANNEL = "apkpc";

    private static final Map<Integer, Entry> DISPLAYS = new LinkedHashMap<Integer, Entry>();

    private ServerSocket server;
    private int seq = 0;

    static class Entry {
        VirtualDisplay vd;
        int displayId;
        int w;
        int h;
        int dpi;
        // JPEG path
        ImageReader reader;
        // H.264 path
        MediaCodec codec;
        Surface inputSurface;
        byte[] csd0;
        byte[] csd1;
        volatile OutputStream sink;
        volatile int targetFps = 15;
        volatile boolean running;
        volatile long dropped;
        volatile long sent;
        Thread pump;
    }

    public static String describeDisplays() {
        synchronized (DISPLAYS) {
            if (DISPLAYS.isEmpty()) {
                return "no virtual displays yet";
            }
            StringBuilder sb = new StringBuilder("virtual displays:");
            for (Map.Entry<Integer, Entry> e : DISPLAYS.entrySet()) {
                Entry v = e.getValue();
                sb.append("\n  id ").append(e.getKey())
                        .append("  ").append(v.w).append("x").append(v.h).append(" @").append(v.dpi)
                        .append("dpi  ").append(v.codec != null ? "h264" : "jpeg")
                        .append(v.sink != null ? "  streaming" : "");
            }
            return sb.toString();
        }
    }

    @Override
    public void onCreate() {
        super.onCreate();
        NotificationManager nm = (NotificationManager) getSystemService(NOTIFICATION_SERVICE);
        nm.createNotificationChannel(
                new NotificationChannel(CHANNEL, "APKPC helper", NotificationManager.IMPORTANCE_LOW));
        Notification n = new Notification.Builder(this, CHANNEL)
                .setContentTitle("APKPC helper")
                .setContentText("control port " + PORT)
                .setSmallIcon(android.R.drawable.ic_menu_view)
                .build();
        startForeground(1, n);
        startServer();
    }

    @Override
    public int onStartCommand(Intent intent, int flags, int startId) {
        if (server == null || server.isClosed()) {
            startServer();
        }
        return START_STICKY;
    }

    @Override
    public IBinder onBind(Intent intent) {
        return null;
    }

    @Override
    public void onDestroy() {
        try {
            if (server != null) {
                server.close();
            }
        } catch (IOException ignored) {
        }
        reset();
        super.onDestroy();
    }

    private void startServer() {
        Thread t = new Thread(new Runnable() {
            @Override
            public void run() {
                try {
                    ServerSocket ss = new ServerSocket();
                    ss.setReuseAddress(true);
                    ss.bind(new InetSocketAddress(InetAddress.getByName("127.0.0.1"), PORT), 8);
                    server = ss;
                    Log.i(TAG, "control socket listening on 127.0.0.1:" + PORT);
                    while (!ss.isClosed()) {
                        final Socket s = ss.accept();
                        s.setTcpNoDelay(true);
                        new Thread(new Runnable() {
                            @Override
                            public void run() {
                                handle(s);
                            }
                        }, "client").start();
                    }
                } catch (IOException e) {
                    Log.e(TAG, "server stopped", e);
                }
            }
        }, "accept");
        t.start();
    }

    private void handle(Socket s) {
        try {
            BufferedReader in = new BufferedReader(new InputStreamReader(s.getInputStream(), "UTF-8"));
            OutputStream out = s.getOutputStream();
            String line = in.readLine();
            if (line == null) {
                return;
            }
            Log.i(TAG, "cmd: " + line);
            String[] p = line.trim().split("\\s+");
            String cmd = p[0].toUpperCase();

            if (cmd.equals("PING")) {
                writeLine(out, "OK sdk=" + Build.VERSION.SDK_INT + " abi=" + Build.SUPPORTED_ABIS[0]
                        + " model=" + Build.MODEL + " port=" + PORT + " version=" + VERSION
                        + " uptime=" + (android.os.SystemClock.elapsedRealtime() / 1000));
            } else if (cmd.equals("VERSION")) {
                writeLine(out, "OK version=" + VERSION + " package=" + getPackageName()
                        + " port=" + PORT + " sdk=" + Build.VERSION.SDK_INT);
            } else if (cmd.equals("INFO")) {
                writeLine(out, info());
            } else if (cmd.equals("SELFTEST")) {
                writeLine(out, selfTest());
            } else if (cmd.equals("CREATEH264")) {
                int w = Integer.parseInt(p[1]);
                int h = Integer.parseInt(p[2]);
                int dpi = Integer.parseInt(p[3]);
                int bitrate = p.length > 4 ? Integer.parseInt(p[4]) : 4000000;
                int fps = p.length > 5 ? Integer.parseInt(p[5]) : 30;
                int id = createH264(w, h, dpi, bitrate, fps);
                writeLine(out, id >= 0
                        ? ("OK display=" + id + " path=h264 w=" + w + " h=" + h + " dpi=" + dpi
                        + " bitrate=" + bitrate + " fps=" + fps
                        + " flags=private,own_content_only,untrusted")
                        : "ERR create failed (no AVC encoder with surface input?)");
            } else if (cmd.equals("CREATE")) {
                int w = Integer.parseInt(p[1]);
                int h = Integer.parseInt(p[2]);
                int dpi = Integer.parseInt(p[3]);
                int id = createJpeg(w, h, dpi);
                writeLine(out, id >= 0
                        ? ("OK display=" + id + " path=jpeg w=" + w + " h=" + h + " dpi=" + dpi
                        + " flags=private,own_content_only,untrusted")
                        : "ERR create failed");
            } else if (cmd.equals("LIST")) {
                StringBuilder sb = new StringBuilder("OK");
                synchronized (DISPLAYS) {
                    for (Integer id : DISPLAYS.keySet()) {
                        sb.append(' ').append(id);
                    }
                }
                writeLine(out, sb.toString());
            } else if (cmd.equals("STREAMH264")) {
                int id = Integer.parseInt(p[1]);
                int fps = p.length > 2 ? Integer.parseInt(p[2]) : 0;
                Entry e = get(id);
                if (e == null || e.codec == null) {
                    writeLine(out, "ERR no such h264 display");
                } else {
                    if (fps > 0) {
                        e.targetFps = fps;
                    }
                    writeLine(out, "OK path=h264 fps=" + e.targetFps + " csd=inband");
                    attach(e, out, s, in);
                }
            } else if (cmd.equals("STREAM")) {
                int id = Integer.parseInt(p[1]);
                int fps = p.length > 2 ? Integer.parseInt(p[2]) : 15;
                Entry e = get(id);
                if (e == null || e.reader == null) {
                    writeLine(out, "ERR no such jpeg display");
                } else {
                    writeLine(out, "OK path=jpeg fps=" + fps);
                    streamJpeg(e, fps, out);
                }
            } else if (cmd.equals("DESTROY")) {
                int id = Integer.parseInt(p[1]);
                destroy(id);
                writeLine(out, "OK");
            } else if (cmd.equals("RESET")) {
                reset();
                writeLine(out, "OK");
            } else {
                writeLine(out, "ERR unknown " + cmd);
            }
        } catch (Exception ex) {
            Log.w(TAG, "client error: " + ex);
        } finally {
            try {
                s.close();
            } catch (IOException ignored) {
            }
        }
    }

    // ---------------- display creation ----------------

    private int createJpeg(int w, int h, int dpi) {
        ImageReader reader = ImageReader.newInstance(w, h, PixelFormat.RGBA_8888, 2);
        DisplayManager dm = (DisplayManager) getSystemService(DISPLAY_SERVICE);
        VirtualDisplay vd = dm.createVirtualDisplay("apkpc-" + (++seq), w, h, dpi, reader.getSurface(), 0);
        if (vd == null) {
            reader.close();
            return -1;
        }
        Entry e = new Entry();
        e.vd = vd;
        e.reader = reader;
        e.w = w;
        e.h = h;
        e.dpi = dpi;
        e.displayId = vd.getDisplay().getDisplayId();
        synchronized (DISPLAYS) {
            DISPLAYS.put(e.displayId, e);
        }
        Log.i(TAG, "jpeg display id=" + e.displayId + " " + w + "x" + h);
        return e.displayId;
    }

    private int createH264(int w, int h, int dpi, int bitrate, int fps) {
        try {
            MediaFormat fmt = MediaFormat.createVideoFormat(MediaFormat.MIMETYPE_VIDEO_AVC, w, h);
            fmt.setInteger(MediaFormat.KEY_COLOR_FORMAT,
                    MediaCodecInfo.CodecCapabilities.COLOR_FormatSurface);
            fmt.setInteger(MediaFormat.KEY_BIT_RATE, bitrate);
            fmt.setInteger(MediaFormat.KEY_FRAME_RATE, fps);
            fmt.setInteger(MediaFormat.KEY_I_FRAME_INTERVAL, 1);
            MediaCodec codec = MediaCodec.createEncoderByType(MediaFormat.MIMETYPE_VIDEO_AVC);
            codec.configure(fmt, null, null, MediaCodec.CONFIGURE_FLAG_ENCODE);
            Surface surface = codec.createInputSurface();
            codec.start();

            DisplayManager dm = (DisplayManager) getSystemService(DISPLAY_SERVICE);
            VirtualDisplay vd = dm.createVirtualDisplay("apkpc-" + (++seq), w, h, dpi, surface, 0);
            if (vd == null) {
                codec.stop();
                codec.release();
                surface.release();
                return -1;
            }
            final Entry e = new Entry();
            e.vd = vd;
            e.codec = codec;
            e.inputSurface = surface;
            e.w = w;
            e.h = h;
            e.dpi = dpi;
            e.targetFps = fps;
            e.displayId = vd.getDisplay().getDisplayId();
            synchronized (DISPLAYS) {
                DISPLAYS.put(e.displayId, e);
            }
            startDrain(e);
            Log.i(TAG, "h264 display id=" + e.displayId + " " + w + "x" + h + " @" + fps);
            return e.displayId;
        } catch (Exception ex) {
            Log.e(TAG, "h264 create failed", ex);
            return -1;
        }
    }

    // ---------------- H.264 path ----------------

    private void startDrain(final Entry e) {
        e.running = true;
        Thread t = new Thread(new Runnable() {
            @Override
            public void run() {
                drain(e);
            }
        }, "drain-" + e.displayId);
        e.pump = t;
        t.start();
    }

    private void drain(Entry e) {
        MediaCodec.BufferInfo info = new MediaCodec.BufferInfo();
        long lastWrite = 0;
        long frameMs = 1000L / Math.max(1, e.targetFps);
        while (e.running) {
            int idx;
            try {
                idx = e.codec.dequeueOutputBuffer(info, 10000);
            } catch (IllegalStateException ise) {
                break;
            }
            if (idx == MediaCodec.INFO_OUTPUT_FORMAT_CHANGED) {
                MediaFormat out = e.codec.getOutputFormat();
                if (out.containsKey("csd-0")) {
                    e.csd0 = toBytes(out.getByteBuffer("csd-0"));
                }
                if (out.containsKey("csd-1")) {
                    e.csd1 = toBytes(out.getByteBuffer("csd-1"));
                }
                continue;
            }
            if (idx < 0) {
                continue;
            }
            try {
                ByteBuffer buf = e.codec.getOutputBuffer(idx);
                if (buf != null && info.size > 0) {
                    boolean key = (info.flags & MediaCodec.BUFFER_FLAG_KEY_FRAME) != 0;
                    boolean config = (info.flags & MediaCodec.BUFFER_FLAG_CODEC_CONFIG) != 0;
                    OutputStream sink = e.sink;
                    long now = System.currentTimeMillis();
                    // Frame pacing: drop non-key frames that arrive faster than the target rate.
                    boolean tooSoon = !key && !config && (now - lastWrite) < frameMs;
                    if (sink != null && !tooSoon) {
                        byte[] data = new byte[info.size];
                        buf.position(info.offset);
                        buf.get(data);
                        int flags = 0;
                        if (key) {
                            flags |= 1;
                        }
                        if (config) {
                            flags |= 2;
                        }
                        try {
                            DataOutputStream out = new DataOutputStream(sink);
                            out.writeInt(data.length);
                            out.writeByte(flags);
                            out.write(data);
                            out.flush();
                            e.sent++;
                            lastWrite = now;
                        } catch (IOException ioe) {
                            e.sink = null;
                        }
                    } else {
                        e.dropped++;
                    }
                }
            } finally {
                try {
                    e.codec.releaseOutputBuffer(idx, false);
                } catch (IllegalStateException ignored) {
                }
            }
        }
        Log.i(TAG, "drain ended display=" + e.displayId + " sent=" + e.sent + " dropped=" + e.dropped);
    }

    private void attach(Entry e, OutputStream out, Socket s, BufferedReader in) throws IOException {
        e.sink = out;
        try {
            // Hold the connection open until the client closes it. The drain thread writes
            // frames; this loop only watches for end of stream.
            s.setSoTimeout(500);
            while (e.sink != null) {
                int c;
                try {
                    c = in.read();
                } catch (java.net.SocketTimeoutException te) {
                    continue;
                }
                if (c < 0) {
                    break;
                }
            }
        } finally {
            e.sink = null;
            try {
                s.setSoTimeout(0);
            } catch (Exception ignored) {
            }
        }
    }

    private static byte[] toBytes(ByteBuffer b) {
        if (b == null) {
            return null;
        }
        byte[] a = new byte[b.remaining()];
        b.get(a);
        return a;
    }

    // ---------------- JPEG path ----------------

    private void streamJpeg(Entry e, int fps, OutputStream raw) throws IOException {
        DataOutputStream out = new DataOutputStream(raw);
        long frameMs = 1000L / Math.max(1, fps);
        int sent = 0;
        while (true) {
            long t0 = System.currentTimeMillis();
            Image img;
            try {
                // acquireLatestImage drops stale frames instead of queueing them
                img = e.reader.acquireLatestImage();
            } catch (IllegalStateException ise) {
                break;
            }
            if (img == null) {
                try {
                    Thread.sleep(5);
                } catch (InterruptedException ignored) {
                }
                if (System.currentTimeMillis() - t0 < frameMs) {
                    continue;
                }
                continue;
            }
            byte[] jpeg;
            try {
                Image.Plane plane = img.getPlanes()[0];
                ByteBuffer buf = plane.getBuffer();
                int rowStride = plane.getRowStride();
                int pixelStride = plane.getPixelStride();
                int bmpW = e.w;
                if (pixelStride > 0) {
                    bmpW = (rowStride - pixelStride * e.w) / pixelStride + e.w;
                }
                Bitmap bmp = Bitmap.createBitmap(bmpW, e.h, Bitmap.Config.ARGB_8888);
                bmp.copyPixelsFromBuffer(buf);
                if (bmpW != e.w) {
                    Bitmap cropped = Bitmap.createBitmap(bmp, 0, 0, e.w, e.h);
                    bmp.recycle();
                    bmp = cropped;
                }
                ByteArrayOutputStream bos = new ByteArrayOutputStream(1 << 16);
                bmp.compress(Bitmap.CompressFormat.JPEG, 80, bos);
                bmp.recycle();
                jpeg = bos.toByteArray();
            } finally {
                img.close();
            }
            out.writeInt(jpeg.length);
            out.write(jpeg);
            out.flush();
            sent++;
            if (sent == 1) {
                Log.i(TAG, "first jpeg frame " + jpeg.length + " bytes");
            }
            long dt = System.currentTimeMillis() - t0;
            if (dt < frameMs) {
                try {
                    Thread.sleep(frameMs - dt);
                } catch (InterruptedException ignored) {
                }
            }
        }
        Log.i(TAG, "jpeg stream ended after " + sent + " frames");
    }

    // ---------------- lifecycle ----------------

    private Entry get(int id) {
        synchronized (DISPLAYS) {
            return DISPLAYS.get(id);
        }
    }

    private void destroy(int id) {
        Entry e;
        synchronized (DISPLAYS) {
            e = DISPLAYS.remove(id);
        }
        releaseEntry(e);
    }

    private void reset() {
        synchronized (DISPLAYS) {
            for (Entry e : DISPLAYS.values()) {
                releaseEntry(e);
            }
            DISPLAYS.clear();
        }
    }

    private void releaseEntry(Entry e) {
        if (e == null) {
            return;
        }
        e.running = false;
        e.sink = null;
        try {
            if (e.pump != null) {
                e.pump.join(1000);
            }
        } catch (InterruptedException ignored) {
        }
        try {
            if (e.vd != null) {
                e.vd.release();
            }
        } catch (Exception ignored) {
        }
        try {
            if (e.reader != null) {
                e.reader.close();
            }
        } catch (Exception ignored) {
        }
        try {
            if (e.codec != null) {
                e.codec.stop();
                e.codec.release();
            }
        } catch (Exception ignored) {
        }
        try {
            if (e.inputSurface != null) {
                e.inputSurface.release();
            }
        } catch (Exception ignored) {
        }
        Log.i(TAG, "released display " + e.displayId);
    }

    // ---------------- diagnostics ----------------

    private String info() {
        StringBuilder sb = new StringBuilder("OK");
        sb.append(" sdk=").append(Build.VERSION.SDK_INT);
        sb.append(" abi=").append(Build.SUPPORTED_ABIS[0]);
        sb.append(" model=").append(Build.MODEL);
        sb.append(" version=").append(VERSION);
        sb.append(" avc_encoder=").append(avcEncoderName());
        synchronized (DISPLAYS) {
            sb.append(" displays=").append(DISPLAYS.size());
            for (Map.Entry<Integer, Entry> en : DISPLAYS.entrySet()) {
                Entry e = en.getValue();
                sb.append(" [id=").append(en.getKey())
                        .append(" ").append(e.w).append("x").append(e.h)
                        .append(" path=").append(e.codec != null ? "h264" : "jpeg")
                        .append(" sent=").append(e.sent)
                        .append(" dropped=").append(e.dropped)
                        .append("]");
            }
        }
        return sb.toString();
    }

    private String selfTest() {
        StringBuilder sb = new StringBuilder("OK");
        int id = createJpeg(640, 480, 160);
        if (id < 0) {
            return "ERR selftest could not create a virtual display";
        }
        DisplayManager dm = (DisplayManager) getSystemService(DISPLAY_SERVICE);
        Display d = dm.getDisplay(id);
        if (d != null) {
            int flags = d.getFlags();
            // Display.getType() and the TYPE_* constants are hidden API, so report the public
            // flags instead. Values from AOSP Display.java: FLAG_SECURE=1<<1,
            // FLAG_PRIVATE=1<<2, FLAG_PRESENTATION=1<<3. A private virtual display shows
            // FLAG_PRIVATE and not FLAG_PRESENTATION.
            sb.append(" display=").append(id)
                    .append(" name=").append(d.getName())
                    .append(" flags=0x").append(Integer.toHexString(flags))
                    .append(" private=").append((flags & FLAG_PRIVATE_VAL) != 0)
                    .append(" secure=").append((flags & FLAG_SECURE_VAL) != 0)
                    .append(" presentation=").append((flags & FLAG_PRESENTATION_VAL) != 0)
                    .append(" state=").append(d.getState())
                    .append(" mode=").append(d.getMode().getPhysicalWidth())
                    .append("x").append(d.getMode().getPhysicalHeight())
                    .append(" @").append(d.getMode().getRefreshRate());
        } else {
            sb.append(" display=").append(id).append(" lookup=null");
        }
        destroy(id);
        sb.append(" avc_encoder=").append(avcEncoderName());
        sb.append(" sdk=").append(Build.VERSION.SDK_INT);
        sb.append(" created_and_released=true");
        return sb.toString();
    }

    // Public Display flag bits, copied from AOSP android.view.Display (the constants
    // themselves are hidden from the SDK).
    private static final int FLAG_SECURE_VAL = 1 << 1;
    private static final int FLAG_PRIVATE_VAL = 1 << 2;
    private static final int FLAG_PRESENTATION_VAL = 1 << 3;

    private static String avcEncoderName() {
        try {
            MediaCodecList list = new MediaCodecList(MediaCodecList.REGULAR_CODECS);
            for (MediaCodecInfo ci : list.getCodecInfos()) {
                if (!ci.isEncoder()) {
                    continue;
                }
                for (String type : ci.getSupportedTypes()) {
                    if (MediaFormat.MIMETYPE_VIDEO_AVC.equalsIgnoreCase(type)) {
                        MediaCodecInfo.CodecCapabilities caps = ci.getCapabilitiesForType(type);
                        for (int c : caps.colorFormats) {
                            if (c == MediaCodecInfo.CodecCapabilities.COLOR_FormatSurface) {
                                return ci.getName();
                            }
                        }
                    }
                }
            }
        } catch (Exception ignored) {
        }
        return "none";
    }

    private static void writeLine(OutputStream out, String s) throws IOException {
        out.write((s + "\n").getBytes("UTF-8"));
        out.flush();
    }
}
