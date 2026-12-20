import com.sun.jna.Memory;
import com.sun.jna.Native;
import com.sun.jna.platform.mac.SystemB;

// Run against a host dispatch library before packaging the iOS binary.
public class JnaLink {
    public static void main(String[] args) {
        Native.getLastError();
        if (Native.POINTER_SIZE != 8 || !"5.13.0".equals(Native.VERSION)) throw new AssertionError();
        try (Memory m = new Memory(8)) {
            m.setLong(0, 123456789L);
            if (m.getLong(0) != 123456789L) throw new AssertionError();
        }
        System.out.println("JNA dispatch OK " + SystemB.class.getName());
    }
}
