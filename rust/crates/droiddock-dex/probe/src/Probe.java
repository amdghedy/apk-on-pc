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
