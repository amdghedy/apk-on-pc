package com.runapkapponpc.helper;

import android.app.Activity;
import android.content.Intent;
import android.os.Build;
import android.os.Bundle;
import android.widget.TextView;

public class MainActivity extends Activity {

    private TextView status;

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        status = new TextView(this);
        status.setTextSize(15f);
        status.setPadding(48, 72, 48, 48);
        setContentView(status);
        startForegroundService(new Intent(this, HelperService.class));
    }

    @Override
    protected void onResume() {
        super.onResume();
        status.setText(banner());
    }

    private String banner() {
        return "APKPC helper " + HelperService.VERSION + "\n"
                + "sdk " + Build.VERSION.SDK_INT + "  abi " + Build.SUPPORTED_ABIS[0] + "\n"
                + "model " + Build.MODEL + "\n\n"
                + "control+frame port " + HelperService.PORT + " (127.0.0.1)\n"
                + "host: adb forward tcp:" + HelperService.PORT + " tcp:" + HelperService.PORT + "\n\n"
                + "PING | VERSION | INFO | SELFTEST\n"
                + "CREATEH264 w h dpi [bitrate] [fps]  -> display + H.264 stream\n"
                + "CREATE w h dpi                      -> display + JPEG fallback\n"
                + "LIST | STREAMH264 id [fps] | STREAM id [fps] | DESTROY id | RESET\n\n"
                + HelperService.describeDisplays();
    }
}
