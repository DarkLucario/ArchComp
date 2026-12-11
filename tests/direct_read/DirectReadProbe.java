package com.romcomp.app;

import android.app.Activity;
import android.app.Instrumentation;
import android.content.ContentProvider;
import android.content.ContentResolver;
import android.content.ContentValues;
import android.content.Context;
import android.content.res.AssetFileDescriptor;
import android.database.Cursor;
import android.net.Uri;
import android.os.Bundle;
import android.os.ParcelFileDescriptor;
import android.os.SystemClock;
import android.system.ErrnoException;
import android.system.Os;
import android.system.OsConstants;
import android.system.StructStat;
import java.io.File;
import java.io.FileNotFoundException;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.io.RandomAccessFile;
import java.nio.file.Files;
import java.security.MessageDigest;
import java.util.Locale;
import java.util.Random;

public final class DirectReadProbe extends Instrumentation {
    private static final String AUTHORITY = "com.romcomp.directreadprobe.fixtures";
    private static final int PREFIX_SIZE = 256 * 1024;
    private static final int SLICE_START = 32;
    private static final MainActivity.CompressionProgress NO_PROGRESS = (pass, passes, done, total) -> {};
    private static final InputStaging.Progress NO_COPY_PROGRESS = (name, copied, total) -> {};

    static { System.loadLibrary("rom_compressor"); }

    private static native String encodeDescriptor(int fd, String output, MainActivity.CompressionProgress progress);

    @Override public void onCreate(Bundle arguments) {
        super.onCreate(arguments);
        start();
    }

    @Override public void onStart() {
        try {
            Context context = getTargetContext();
            File files = context.getFilesDir();
            ContentResolver resolver = context.getContentResolver();
            makeFixtures(files);
            compare(resolver, files, "patterned");
            compare(resolver, files, "sparse");
            checkFallback(resolver, files, "pipe");
            checkFallback(resolver, files, "slice");
            checkInvalid(resolver, files);
            finish(Activity.RESULT_OK, new Bundle());
        } catch (Exception | AssertionError error) {
            Bundle result = new Bundle();
            result.putString("stream", "\n" + android.util.Log.getStackTraceString(error));
            finish(Activity.RESULT_CANCELED, result);
        }
    }

    private void compare(ContentResolver resolver, File files, String name) throws Exception {
        String priorHash = null;
        for (int trial = 1; trial <= 2; trial++) {
            for (boolean direct : trial == 1 ? new boolean[]{false, true} : new boolean[]{true, false}) {
                String method = direct ? "direct" : "staged";
                File output = new File(files, name + "-" + method + "-" + trial + ".rvz");
                File copy = new File(files, name + "-input-copy.iso");
                Files.deleteIfExists(output.toPath());
                long started = SystemClock.elapsedRealtimeNanos();
                double preparation;
                if (direct) {
                    try (AssetFileDescriptor asset = resolver.openAssetFileDescriptor(uri(name), "r")) {
                        if (!isWholeSeekableFile(asset)) throw new AssertionError("Expected a direct descriptor");
                        preparation = elapsed(started);
                        check(encodeDescriptor(asset.getParcelFileDescriptor().getFd(), output.getPath(), NO_PROGRESS));
                    }
                } else {
                    try {
                        InputStaging.copy(resolver, uri(name), copy, name, "rvz", NO_COPY_PROGRESS);
                        preparation = elapsed(started);
                        check(MainActivity.encodeRom("rvz", copy.getPath(), output.getPath(), NO_PROGRESS));
                    } finally {
                        Files.deleteIfExists(copy.toPath());
                    }
                }
                double total = elapsed(started);
                String hash = digest(output);
                if (priorHash != null && !priorHash.equals(hash)) throw new AssertionError("Different RVZ output");
                priorHash = hash;
                log(String.format(Locale.ROOT, "%s %s %d prep_ms=%.3f total_ms=%.3f bytes=%d sha256=%s",
                    name, method, trial, preparation, total, output.length(), hash));
            }
        }
        log(name + " source_sha256=" + digest(new File(files, name + ".iso")));
    }

    private void checkFallback(ContentResolver resolver, File files, String name) throws Exception {
        try (AssetFileDescriptor asset = resolver.openAssetFileDescriptor(uri(name), "r")) {
            if (isWholeSeekableFile(asset)) throw new AssertionError("Unsafe source accepted: " + name);
        }
        File copy = new File(files, name + "-input-copy.iso");
        try {
            InputStaging.copy(resolver, uri(name), copy, name, "rvz", NO_COPY_PROGRESS);
            if (!digest(copy).equals(digest(new File(files, "small.iso")))) {
                throw new AssertionError("Fallback changed the input bytes: " + name);
            }
            File output = new File(files, name + "-fallback.rvz");
            Files.deleteIfExists(output.toPath());
            check(MainActivity.encodeRom("rvz", copy.getPath(), output.getPath(), NO_PROGRESS));
            log(name + " fallback_sha256=" + digest(output));
        } finally {
            Files.deleteIfExists(copy.toPath());
        }
    }

    private void checkInvalid(ContentResolver resolver, File files) throws Exception {
        File output = new File(files, "invalid.rvz");
        try (AssetFileDescriptor asset = resolver.openAssetFileDescriptor(uri("invalid"), "r")) {
            if (!isWholeSeekableFile(asset)) throw new AssertionError("Invalid fixture was not seekable");
            String result = encodeDescriptor(asset.getParcelFileDescriptor().getFd(), output.getPath(), NO_PROGRESS);
            if (!result.contains("disc signature") || output.exists()) {
                throw new AssertionError("Invalid input did not fail cleanly: " + result);
            }
        }
        log("invalid ISO rejected without leaving an output file");
    }

    private static boolean isWholeSeekableFile(AssetFileDescriptor asset) {
        if (asset == null || asset.getStartOffset() != 0) return false;
        try {
            StructStat stat = Os.fstat(asset.getFileDescriptor());
            long declared = asset.getDeclaredLength();
            return OsConstants.S_ISREG(stat.st_mode)
                && (declared == AssetFileDescriptor.UNKNOWN_LENGTH || declared == stat.st_size)
                && Os.lseek(asset.getFileDescriptor(), 0, OsConstants.SEEK_CUR) == 0;
        } catch (ErrnoException error) {
            return false;
        }
    }

    private static void makeFixtures(File files) throws IOException {
        byte[] pattern = new byte[PREFIX_SIZE];
        new Random(953).nextBytes(pattern);
        byte[] header = pattern.clone();
        header[28] = (byte) 0xc2;
        header[29] = 0x33;
        header[30] = (byte) 0x9f;
        header[31] = 0x3d;
        Files.write(new File(files, "small.iso").toPath(), header);
        Files.write(new File(files, "invalid.iso").toPath(), new byte[128]);
        try (OutputStream out = Files.newOutputStream(new File(files, "patterned.iso").toPath())) {
            out.write(header);
            for (int group = 1; group < 320; group++) out.write(pattern);
        }
        try (RandomAccessFile out = new RandomAccessFile(new File(files, "sparse.iso"), "rw")) {
            out.setLength(0);
            out.write(header);
            out.setLength(256L * 1024 * 1024);
        }
        try (OutputStream out = Files.newOutputStream(new File(files, "window.bin").toPath())) {
            out.write(new byte[SLICE_START]);
            out.write(header);
            out.write(new byte[SLICE_START]);
        }
    }

    private static String digest(File file) throws Exception {
        MessageDigest sha = MessageDigest.getInstance("SHA-256");
        byte[] buffer = new byte[256 * 1024];
        try (InputStream input = Files.newInputStream(file.toPath())) {
            int count;
            while ((count = input.read(buffer)) != -1) sha.update(buffer, 0, count);
        }
        StringBuilder hash = new StringBuilder();
        for (byte value : sha.digest()) hash.append(String.format(Locale.ROOT, "%02x", value & 0xff));
        return hash.toString();
    }

    private static double elapsed(long started) {
        return (SystemClock.elapsedRealtimeNanos() - started) / 1_000_000.0;
    }

    private static Uri uri(String name) {
        return Uri.parse("content://" + AUTHORITY + "/" + name);
    }

    private static void check(String result) throws IOException {
        if (!result.isEmpty()) throw new IOException(result);
    }

    private void log(String message) {
        Bundle status = new Bundle();
        status.putString("stream", "\n" + message + "\n");
        sendStatus(0, status);
    }

    public static final class FixtureProvider extends ContentProvider {
        @Override public boolean onCreate() { return true; }
        @Override public String getType(Uri uri) { return "application/octet-stream"; }
        @Override public Cursor query(Uri uri, String[] columns, String where, String[] args, String order) { return null; }
        @Override public Uri insert(Uri uri, ContentValues values) { throw new UnsupportedOperationException(); }
        @Override public int update(Uri uri, ContentValues values, String where, String[] args) { throw new UnsupportedOperationException(); }
        @Override public int delete(Uri uri, String where, String[] args) { throw new UnsupportedOperationException(); }

        @Override public AssetFileDescriptor openAssetFile(Uri uri, String mode) throws FileNotFoundException {
            File files = getContext().getFilesDir();
            String name = uri.getLastPathSegment();
            if (!"r".equals(mode) || name == null) throw new FileNotFoundException();
            switch (name) {
                case "patterned":
                case "sparse":
                case "invalid":
                    return new AssetFileDescriptor(open(files, name + ".iso"), 0, AssetFileDescriptor.UNKNOWN_LENGTH);
                case "slice":
                    return new AssetFileDescriptor(open(files, "window.bin"), SLICE_START, PREFIX_SIZE);
                case "pipe":
                    try {
                        ParcelFileDescriptor[] pipe = ParcelFileDescriptor.createPipe();
                        new Thread(() -> {
                            try (OutputStream output = new ParcelFileDescriptor.AutoCloseOutputStream(pipe[1])) {
                                Files.copy(new File(files, "small.iso").toPath(), output);
                            } catch (IOException ignored) {
                                // The direct-read check closes the first pipe without reading it.
                            }
                        }, "probe-pipe").start();
                        return new AssetFileDescriptor(pipe[0], 0, AssetFileDescriptor.UNKNOWN_LENGTH);
                    } catch (IOException error) {
                        throw new FileNotFoundException(error.toString());
                    }
                default:
                    throw new FileNotFoundException(name);
            }
        }

        private static ParcelFileDescriptor open(File folder, String name) throws FileNotFoundException {
            return ParcelFileDescriptor.open(new File(folder, name), ParcelFileDescriptor.MODE_READ_ONLY);
        }
    }
}
