package com.romcomp.app;

import java.util.Locale;

/** Converts encoder progress to a progress-bar position and status text. */
final class ProgressText {
    static final int MAX = 1000;

    private ProgressText() {}

    static int barValue(int pass, int passes, long done, long total) {
        double fraction = total > 0 ? done / (double) total : 1;
        return (int) Math.min(MAX - 1, (pass - 1 + fraction) * MAX / passes);
    }

    static String status(String label, int pass, int passes, long done, long total) {
        String phase = pass > passes ? "Storing" : total <= 0 ? "Finishing" : "Compressing";
        return phase + " " + label + " · " + String.format(Locale.getDefault(),
            "%.1f%%", barValue(pass, passes, done, total) / 10.0);
    }

    static String error(Exception error) {
        return error.getMessage() == null ? error.toString() : error.getMessage();
    }
}
