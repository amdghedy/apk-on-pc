#!/bin/bash
# Builds probe/classes.dex from Probe.java using javac + d8, so the Rust
# interpreter has a real DEX to execute (not a hand-written fixture).
set -e
export JAVA_HOME=/downloads/jdk/jdk-17.0.21.1+2
export PATH=$JAVA_HOME/bin:$PATH
BT=/downloads/sdk/android/build-tools/android-11
PROJ=$(cd "$(dirname "$0")/.." && pwd)
WORK=$PROJ/probe
rm -rf "$WORK"
mkdir -p "$WORK/src" "$WORK/classes" "$WORK/dex"

cat > "$WORK/src/Probe.java" <<'JAVA'
public class Probe {
    public static int answer() {
        return 42;
    }

    public static int add(int a, int b) {
        return a + b;
    }

    public static int mul(int a, int b) {
        return a * b;
    }

    public static String greet() {
        return "hello from dex";
    }

    public static int sumTo(int n) {
        int s = 0;
        for (int i = 0; i <= n; i++) {
            s += i;
        }
        return s;
    }
}
JAVA

javac --release 8 -d "$WORK/classes" "$WORK/src/Probe.java"
"$BT/d8" --min-api 30 --output "$WORK/dex" "$WORK/classes/Probe.class"
ls -l "$WORK/dex/classes.dex"
echo "probe dex built at $WORK/dex/classes.dex"
