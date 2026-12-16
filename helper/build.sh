#!/bin/bash
# Builds apkpc-helper.apk with plain SDK tools (no gradle).
# compileSdk 32 (Android 12L), minSdk 30, targetSdk 32.
export JAVA_HOME=/downloads/jdk/jdk-17.0.21.1+2
export PATH=$JAVA_HOME/bin:$PATH
set -e
SDK=/downloads/sdk/android
BT=$(ls -d $SDK/build-tools/* | head -1)
PLAT=$SDK/platforms/android-12/android.jar
PROJ=/downloads/apkpc-helper
SRC=$PROJ/app/src/main/java
MAN=$PROJ/app/src/main/AndroidManifest.xml
OUT=$PROJ/build
rm -rf "$OUT"
mkdir -p "$OUT/classes" "$OUT/dex"

echo "javac (android-32)"
javac -source 8 -target 8 -bootclasspath "$PLAT" -d "$OUT/classes" \
  $(find "$SRC" -name '*.java')

echo "d8"
"$BT/d8" --lib "$PLAT" --release --min-api 30 --output "$OUT/dex" \
  $(find "$OUT/classes" -name '*.class')

echo "aapt2 link"
"$BT/aapt2" link -o "$OUT/base.apk" \
  --manifest "$MAN" \
  -I "$PLAT" \
  --min-sdk-version 30 --target-sdk-version 32 \
  --version-code 2 --version-name 0.2.0

echo "add dex"
cp "$OUT/base.apk" "$OUT/unsigned.apk"
(cd "$OUT/dex" && zip -q -X "$OUT/unsigned.apk" classes.dex)

echo "zipalign"
"$BT/zipalign" -f 4 "$OUT/unsigned.apk" "$OUT/aligned.apk"

if [ ! -f "$PROJ/debug.keystore" ]; then
  keytool -genkeypair -keystore "$PROJ/debug.keystore" -storepass android -keypass android \
    -alias apkpc -keyalg RSA -keysize 2048 -validity 10000 \
    -dname "CN=APKPC Helper, O=Amdg, C=EG" >/dev/null 2>&1
fi

echo "sign"
"$BT/apksigner" sign --ks "$PROJ/debug.keystore" --ks-pass pass:android --key-pass pass:android \
  --out "$PROJ/apkpc-helper.apk" "$OUT/aligned.apk"

echo "verify"
"$BT/apksigner" verify --print-certs "$PROJ/apkpc-helper.apk" | head -3
"$BT/aapt2" dump badging "$PROJ/apkpc-helper.apk" | grep -E "^package|sdkVersion|targetSdkVersion|launchable-activity|application-label" | head -8
ls -l "$PROJ/apkpc-helper.apk"
