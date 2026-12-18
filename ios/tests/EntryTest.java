import java.util.*;
public class EntryTest {
    static native void test(int install);
    public static class Sink {
        static int called;
        public static void main(String[] args) {
            var a=Arrays.asList(args);
            if(!a.get(a.indexOf("--version")+1).equals(called==0?"1.20.1":called==1?"1.21.11":"26.2") ||
               !a.get(a.indexOf("--assetIndex")+1).equals(called==0?"5":called==1?"29":"32")) throw new AssertionError(a);
            if(a.size()!=20 || a.contains("--demo") || !a.get(a.indexOf("--username")+1).equals("Test_01") ||
               !a.get(a.indexOf("--accessToken")+1).equals(called==0?"0":"synthetic-session-for-test") ||
               !a.get(a.indexOf("--userType")+1).equals(called==0?"legacy":"msa") ||
               !a.get(a.indexOf("--gameDir")+1).equals("quartz-vanilla")) throw new AssertionError();
            called++;
        }
    }
    public static void main(String[] args) {
        System.load(args[0]);
        test(1); test(2); test(3);
        try { test(0); throw new AssertionError(); } catch(IllegalStateException good) {}
        if(Sink.called!=3) throw new AssertionError();
        System.out.println("JNI entry and missing session checks OK");
    }
}
