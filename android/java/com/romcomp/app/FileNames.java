package com.romcomp.app;

import java.io.File;
import java.io.IOException;
import java.util.Locale;
import java.util.Set;

/** Input validation and output naming shared by single and batch conversions. */
final class FileNames {
    private FileNames() {}

    static void validateInput(String format, String name) throws IOException {
        if (format == null) throw new IOException("Choose a conversion first.");
        if (!"chd-cd".equals(format) && !"zip".equals(format) && !"7z".equals(format)
                && !name.toLowerCase(Locale.ROOT).endsWith(".iso")) {
            throw new IOException("Choose an ISO for this conversion.");
        }
    }

    static String output(String format, String name) {
        int dot = name.lastIndexOf('.');
        String stem = dot > 0 ? name.substring(0, dot) : name;
        return stem + "." + (format.startsWith("chd") ? "chd" : format);
    }

    /** Adds a numeric suffix if needed. {@code used} holds lowercase names and gains the result. */
    static String reserve(String name, Set<String> used) {
        int extension = name.lastIndexOf('.');
        String candidate = name;
        for (int suffix = 2; !used.add(candidate.toLowerCase(Locale.ROOT)); suffix++) {
            candidate = name.substring(0, extension) + " (" + suffix + ")" + name.substring(extension);
        }
        return candidate;
    }

    /** Resolves a provider-supplied name without letting it leave {@code folder}. */
    static File local(File folder, String name) throws IOException {
        if (name.isEmpty() || ".".equals(name) || "..".equals(name)
                || name.indexOf('/') >= 0 || name.indexOf('\\') >= 0) {
            throw new IOException("Unsupported filename: " + name);
        }
        return new File(folder, name);
    }
}
