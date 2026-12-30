package com.romcomp.app;

import android.content.ContentResolver;
import android.content.res.AssetFileDescriptor;
import android.net.Uri;
import android.os.SystemClock;
import java.io.BufferedInputStream;
import java.io.File;
import java.io.IOException;
import java.io.OutputStream;
import java.nio.file.Files;
import java.nio.file.StandardOpenOption;
import java.util.Locale;

/** Copies a document into private storage and checks its disc header first. */
final class InputStaging {
    interface Progress {
        void onCopy(String name, long copied, long total);
    }

    private InputStaging() {}

    static void copy(ContentResolver resolver, Uri uri, File output, String name, String format,
            Progress progress) throws IOException {
        progress.onCopy(name, 0, -1);
        try (AssetFileDescriptor source = resolver.openAssetFileDescriptor(uri, "r")) {
            if (source == null) throw new IOException("The storage provider could not read the file.");
            long total = source.getLength();
            progress.onCopy(name, 0, total);
            byte[] buffer = new byte[256 * 1024];
            try (BufferedInputStream input = new BufferedInputStream(source.createInputStream(), buffer.length)) {
                validateDiscHeader(input, format);
                try (OutputStream staged = Files.newOutputStream(output.toPath(), StandardOpenOption.CREATE_NEW,
                        StandardOpenOption.WRITE)) {
                    long copied = 0;
                    long lastUpdate = SystemClock.elapsedRealtime();
                    int count;
                    while ((count = input.read(buffer)) != -1) {
                        staged.write(buffer, 0, count);
                        copied += count;
                        long now = SystemClock.elapsedRealtime();
                        if (now - lastUpdate >= 300) {
                            progress.onCopy(name, copied, total >= copied ? total : -1);
                            lastUpdate = now;
                        }
                    }
                    if (source.getDeclaredLength() >= 0 && copied != source.getDeclaredLength()) {
                        throw new IOException("The storage provider ended the copy before the full file arrived.");
                    }
                    progress.onCopy(name, copied, total == copied ? total : -1);
                }
            }
        }
    }

    private static void validateDiscHeader(BufferedInputStream input, String format) throws IOException {
        if (!"cso".equals(format) && !"rvz".equals(format)) return;
        byte[] header = new byte[32];
        input.mark(header.length);
        int offset = 0;
        while (offset < header.length) {
            int count = input.read(header, offset, header.length - offset);
            if (count == -1) break;
            offset += count;
        }
        input.reset();
        boolean nintendoDisc = offset == header.length &&
            ((header[24] == 0x5d && header[25] == 0x1c && header[26] == (byte) 0x9e && header[27] == (byte) 0xa3)
                || (header[28] == (byte) 0xc2 && header[29] == 0x33 && header[30] == (byte) 0x9f && header[31] == 0x3d));
        if (nintendoDisc && "cso".equals(format)) {
            throw new IOException("This is a GameCube or Wii image. Choose Nintendo GameCube or Nintendo Wii to convert it to RVZ.");
        }
        if (!nintendoDisc && "rvz".equals(format)) {
            throw new IOException("Choose an uncompressed GameCube or Wii ISO for RVZ conversion.");
        }
    }

    static String status(String name, long copied, long total) {
        double mib = 1024.0 * 1024.0;
        String amount = total > 0
            ? String.format(Locale.getDefault(), "%.1f / %.1f MiB", copied / mib, total / mib)
            : String.format(Locale.getDefault(), "%.1f MiB", copied / mib);
        return "Copying " + name + " · " + amount;
    }

    static int barValue(long copied, long total) {
        return total > 0 ? (int) Math.min(ProgressText.MAX, copied * (double) ProgressText.MAX / total) : 0;
    }
}
