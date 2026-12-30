package com.romcomp.app;

import android.content.ContentResolver;
import android.content.Context;
import android.net.Uri;
import java.io.File;
import java.io.IOException;
import java.nio.file.Files;
import java.util.List;
import java.util.SortedMap;

/** Copies inputs into private storage and encodes them to a staged file in the app cache. */
final class RomCompressor {
    static final class Staged {
        final File file;
        final long inputBytes;

        Staged(File file, long inputBytes) {
            this.file = file;
            this.inputBytes = inputBytes;
        }
    }

    private final ContentResolver resolver;
    private final File cache;

    RomCompressor(Context context) {
        resolver = context.getContentResolver();
        cache = context.getCacheDir();
    }

    /**
     * The caller owns the staged file and must delete it.
     *
     * @param items one input, or every file for a solid 7z
     * @param name display name of the first input
     * @param siblings files beside a CUE sheet, by name
     */
    Staged compress(String format, List<Uri> items, String name, SortedMap<String, Uri> siblings,
            InputStaging.Progress onCopy, NativeEncoder.Progress onProgress) throws IOException {
        boolean cd = "chd-cd".equals(format);
        boolean solid = "7z".equals(format);
        File folder = Files.createTempDirectory(cache.toPath(), "rom-input-").toFile();
        File staged = null;
        boolean encoded = false;
        try {
            File input = solid ? folder : FileNames.local(folder, cd || "zip".equals(format) ? name : "source.iso");
            long inputBytes = 0;
            if (solid) {
                for (Uri item : items) {
                    String filename = Documents.name(resolver, item);
                    inputBytes += stage(item, FileNames.local(folder, filename), filename, format, onCopy);
                }
            } else {
                inputBytes = stage(items.get(0), input, name, format, onCopy);
            }
            if (cd) {
                for (String track : NativeEncoder.cueTracks(input)) {
                    Uri trackUri = siblings.get(track);
                    if (trackUri == null) throw new IOException("Missing track: " + track);
                    inputBytes += stage(trackUri, FileNames.local(folder, track), track, format, onCopy);
                }
            }
            staged = File.createTempFile("rom-result-", ".tmp", cache);
            if (!staged.delete()) throw new IOException("Could not reserve the output path.");
            NativeEncoder.encode(format, input, staged, onProgress);
            encoded = true;
            return new Staged(staged, inputBytes);
        } finally {
            if (!encoded && staged != null) staged.delete();
            File[] files = folder.listFiles();
            if (files != null) for (File file : files) file.delete();
            folder.delete();
        }
    }

    private long stage(Uri source, File target, String name, String format, InputStaging.Progress onCopy)
            throws IOException {
        InputStaging.copy(resolver, source, target, name, format, onCopy);
        return target.length();
    }
}
