package com.romcomp.app;

import android.content.ContentResolver;
import android.content.Context;
import android.net.Uri;
import android.provider.DocumentsContract;
import java.io.File;
import java.io.IOException;
import java.util.ArrayList;
import java.util.Collections;
import java.util.HashSet;
import java.util.List;
import java.util.Locale;
import java.util.Set;
import java.util.SortedMap;
import java.util.TreeMap;

/** Compresses inputs one by one into a folder. A failed input does not stop the rest. */
final class BatchRunner {
    private static final int MAX_REPORTED_FAILURES = 10;

    interface Listener {
        void onStage(String message);
        void onCopy(String message, long copied, long total);
        void onCompress(String message, int barValue);
    }

    static final class Result {
        final int saved;
        final int failed;
        /** At most the first ten failures. */
        final List<String> failures;

        Result(int saved, int failed, List<String> failures) {
            this.saved = saved;
            this.failed = failed;
            this.failures = failures;
        }
    }

    private final ContentResolver resolver;
    private final RomCompressor compressor;
    private final Listener listener;

    BatchRunner(Context context, Listener listener) {
        resolver = context.getContentResolver();
        compressor = new RomCompressor(context);
        this.listener = listener;
    }

    /** Throws only when a folder cannot be read. */
    Result run(String format, List<Uri> items, Uri cueFolder, Uri destination) throws IOException {
        SortedMap<String, Uri> siblings = cueFolder == null
            ? new TreeMap<>() : Documents.children(resolver, cueFolder, false);
        Set<String> usedNames = new HashSet<>();
        for (String existing : Documents.children(resolver, destination, true).keySet()) {
            usedNames.add(existing.toLowerCase(Locale.ROOT));
        }
        int saved = 0;
        List<String> failures = new ArrayList<>();
        for (int i = 0; i < items.size(); i++) {
            String label = "File " + (i + 1);
            try {
                String name = Documents.name(resolver, items.get(i));
                label = name;
                FileNames.validateInput(format, name);
                convert(format, items.get(i), name, (i + 1) + " of " + items.size() + " · ",
                    siblings, usedNames, destination);
                saved++;
            } catch (Exception error) {
                if (failures.size() < MAX_REPORTED_FAILURES) failures.add(label + " — " + ProgressText.error(error));
            }
        }
        return new Result(saved, items.size() - saved, failures);
    }

    private void convert(String format, Uri item, String name, String position, SortedMap<String, Uri> siblings,
            Set<String> usedNames, Uri destination) throws IOException {
        String step = position + name;
        listener.onStage("Preparing " + step);
        File staged = compressor.compress(format, Collections.singletonList(item), name, siblings,
            (file, copied, total) -> listener.onCopy(position + InputStaging.status(file, copied, total), copied, total),
            (pass, passes, done, total) -> listener.onCompress(
                ProgressText.status(step, pass, passes, done, total),
                ProgressText.barValue(pass, passes, done, total))).file;
        try {
            listener.onStage("Saving " + step);
            save(staged, FileNames.reserve(FileNames.output(format, name), usedNames), destination);
        } finally {
            staged.delete();
        }
    }

    private void save(File staged, String name, Uri destination) throws IOException {
        Uri folder = DocumentsContract.buildDocumentUriUsingTree(destination,
            DocumentsContract.getTreeDocumentId(destination));
        Uri created = DocumentsContract.createDocument(resolver, folder, "application/octet-stream", name);
        if (created == null) throw new IOException("The storage provider could not create the output.");
        try {
            Documents.write(resolver, staged, created);
        } catch (Exception error) {
            Documents.deleteQuietly(resolver, created);
            throw error;
        }
    }
}
