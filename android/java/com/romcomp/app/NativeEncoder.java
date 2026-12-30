package com.romcomp.app;

import java.io.File;
import java.io.IOException;

/** Java side of the JNI functions in {@code src/android.rs}. */
final class NativeEncoder {
    static { System.loadLibrary("rom_compressor"); }

    private static final String ERROR_PREFIX = "error: ";

    interface Progress {
        /** A total of zero means the pass is finishing. An optional extra pass can exceed {@code passes}. */
        void onProgress(int pass, int passes, long done, long total);
    }

    private NativeEncoder() {}

    private static native String encodeRom(String format, String input, String output, Progress progress);
    private static native String cueFiles(String input);

    /** Encodes to a file that must not exist yet. A failed conversion leaves no output. */
    static void encode(String format, File input, File output, Progress progress) throws IOException {
        check(encodeRom(format, input.getAbsolutePath(), output.getAbsolutePath(), progress));
    }

    static String[] cueTracks(File cue) throws IOException {
        return check(cueFiles(cue.getAbsolutePath())).split("\n");
    }

    static String check(String result) throws IOException {
        if (result.startsWith(ERROR_PREFIX)) throw new IOException(result.substring(ERROR_PREFIX.length()));
        return result;
    }
}
