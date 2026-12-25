package quartz.ios.runtime;

import java.lang.instrument.*;
import java.security.*;
import java.util.HexFormat;
import jdk.internal.org.objectweb.asm.*;
import jdk.internal.org.objectweb.asm.tree.*;
import static jdk.internal.org.objectweb.asm.Opcodes.*;

// Only the audited vanilla VertexBuffer layout. Leave unknown bytecode untouched.
// The signed game file on disk is never changed. All GL calls stay on the render thread.
public final class LazyVertex implements ClassFileTransformer {
    private static final String HASH="adab707706a714f9fe52afbaff9ffff586eabd8a25763dc30deb8b6b029b9ada";
    public static void premain(String args, Instrumentation inst) {
        inst.addTransformer(new LazyVertex());
        System.err.println("LAZY_VERTEX ready");
    }

    @Override public byte[] transform(ClassLoader loader,String name,Class<?> old,
            ProtectionDomain source,byte[] bytes) {
        if (!"eim".equals(name) || old!=null) return null;
        try {
            if (!HASH.equals(HexFormat.of().formatHex(MessageDigest.getInstance("SHA-256").digest(bytes)))) {
                System.err.println("LAZY_VERTEX skipped unknown layout");
                return null;
            }
            ClassNode node=new ClassNode();
            new ClassReader(bytes).accept(node,0);
            for (MethodNode m:node.methods) {
                if (m.name.equals("<init>")) {
                    // Keep the original constructor up through assertOnRenderThread.
                    for (AbstractInsnNode ins:m.instructions.toArray()) {
                        if (ins instanceof MethodInsnNode call && call.name.equals("assertOnRenderThread")) {
                            while (ins.getNext()!=null) m.instructions.remove(ins.getNext());
                            m.instructions.add(new InsnNode(RETURN));
                            m.localVariables=null;
                            break;
                        }
                    }
                } else if (m.desc.equals("()V") && (m.name.equals("a") || m.name.equals("close"))) {
                    boolean close=m.name.equals("close");
                    InsnList code=new InsnList();
                    LabelNode original=new LabelNode();
                    // 0 = never bound, positive = real VAO, -1 = already closed.
                    code.add(new VarInsnNode(ALOAD,0));
                    code.add(new FieldInsnNode(GETFIELD,name,"d","I"));
                    code.add(new JumpInsnNode(IFNE,original));
                    for (String field:new String[]{"b","c","d"}) {
                        code.add(new VarInsnNode(ALOAD,0));
                        if (close) code.add(new InsnNode(ICONST_M1));
                        else code.add(new MethodInsnNode(INVOKESTATIC,
                            "com/mojang/blaze3d/platform/GlStateManager",
                            field.equals("d")?"_glGenVertexArrays":"_glGenBuffers","()I",false));
                        code.add(new FieldInsnNode(PUTFIELD,name,field,"I"));
                    }
                    if (close) code.add(new InsnNode(RETURN));
                    code.add(original);
                    code.add(new FrameNode(F_SAME,0,null,0,null));
                    m.instructions.insert(code);
                }
            }
            ClassWriter writer=new ClassWriter(ClassWriter.COMPUTE_MAXS);
            node.accept(writer);
            byte[] patched=writer.toByteArray();
            System.err.println("LAZY_VERTEX deferred until first bind");
            return patched;
        } catch (Exception | LinkageError e) {
            System.err.println("LAZY_VERTEX skipped "+e);
            return null;
        }
    }
}
