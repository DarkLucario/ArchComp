package com.romcomp.app;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.Service;
import android.content.ContentResolver;
import android.content.Context;
import android.content.Intent;
import android.database.Cursor;
import android.net.Uri;
import android.os.Build;
import android.os.IBinder;
import android.provider.DocumentsContract;
import android.provider.OpenableColumns;
import java.io.File;
import java.io.IOException;
import java.io.OutputStream;
import java.nio.file.Files;
import java.util.ArrayList;
import java.util.HashSet;
import java.util.List;
import java.util.Locale;
import java.util.Set;
import java.util.SortedMap;
import java.util.TreeMap;

public final class RomsBatchService extends Service {
    private static final String CHANNEL = "rom_batch";
    private static final int NOTIFICATION = 41;
    private static final String EXTRA_FORMAT = "format";
    private static final String EXTRA_ITEMS = "items";
    private static final String EXTRA_CUE = "cue";
    private static final String EXTRA_DESTINATION = "destination";
    private Thread worker;

    static void start(Context context, String format, List<Uri> items, Uri cueFolder, Uri destination) {
        Intent intent = new Intent(context, RomsBatchService.class);
        intent.putExtra(EXTRA_FORMAT, format);
        intent.putParcelableArrayListExtra(EXTRA_ITEMS, new ArrayList<>(items));
        if (cueFolder != null) intent.putExtra(EXTRA_CUE, cueFolder);
        intent.putExtra(EXTRA_DESTINATION, destination);
        if (Build.VERSION.SDK_INT >= 26) context.startForegroundService(intent);
        else context.startService(intent);
    }

    @Override public void onCreate() {
        super.onCreate();
        NotificationManager manager = getSystemService(NotificationManager.class);
        manager.createNotificationChannel(new NotificationChannel(CHANNEL, "Batch compression",
            NotificationManager.IMPORTANCE_LOW));
    }

    @Override public int onStartCommand(Intent intent, int flags, int startId) {
        if (worker != null) return START_NOT_STICKY;
        String format = intent.getStringExtra(EXTRA_FORMAT);
        ArrayList<Uri> items = intent.getParcelableArrayListExtra(EXTRA_ITEMS);
        Uri cueFolder = intent.getParcelableExtra(EXTRA_CUE);
        Uri destination = intent.getParcelableExtra(EXTRA_DESTINATION);
        if (items == null || destination == null || format == null) {
            stopSelf(startId);
            return START_NOT_STICKY;
        }
        startForeground(NOTIFICATION, notification("Starting batch…", true));
        worker = new Thread(() -> runBatch(format, items, cueFolder, destination, startId), "rom-background-batch");
        worker.start();
        return START_NOT_STICKY;
    }

    private void runBatch(String format, List<Uri> items, Uri cueFolder, Uri destination, int startId) {
        int saved = 0;
        List<String> failures = new ArrayList<>();
        try {
            SortedMap<String, Uri> siblings = cueFolder == null ? new TreeMap<>() : folderEntries(cueFolder);
            Set<String> usedNames = new HashSet<>();
            for (String existing : folderEntries(destination).keySet()) usedNames.add(existing.toLowerCase(Locale.ROOT));
            Uri outputFolder = DocumentsContract.buildDocumentUriUsingTree(destination,
                DocumentsContract.getTreeDocumentId(destination));
            for (int i = 0; i < items.size(); i++) {
                Uri item = items.get(i);
                int number = i + 1;
                String label = "File " + number;
                File staged = null;
                try {
                    String name = name(item);
                    label = name;
                    validateInput(format, name);
                    String prefix = number + " of " + items.size() + " · ";
                    String labelWithIndex = prefix + name;
                    update("Preparing " + labelWithIndex, 0, true);
                    staged = compress(format, item, name, siblings,
                        (filename, copied, total) -> update(prefix + InputStaging.status(filename, copied, total),
                            InputStaging.barValue(copied, total), total <= 0),
                        (pass, passes, done, total) -> update(
                            MainActivity.compressionStatus(labelWithIndex, pass, passes, done, total),
                            MainActivity.progressValue(pass, passes, done, total), false));
                    update("Saving " + labelWithIndex, 0, true);
                    String output = reserveName(outputFilename(format, name), usedNames);
                    Uri created = DocumentsContract.createDocument(getContentResolver(), outputFolder,
                        "application/octet-stream", output);
                    if (created == null) throw new IOException("The storage provider could not create the output.");
                    try {
                        writeOutput(staged, created);
                    } catch (Exception error) {
                        deleteDocument(created);
                        throw error;
                    }
                    saved++;
                } catch (Exception error) {
                    if (failures.size() < 10) failures.add(label + " — " + errorMessage(error));
                } finally {
                    if (staged != null) staged.delete();
                }
            }
            String result = "Saved " + saved + " of " + items.size() + " files"
                + (saved == items.size() ? "." : "; " + (items.size() - saved) + " failed.");
            if (!failures.isEmpty()) result += ": " + String.join("; ", failures);
            NotificationManager manager = getSystemService(NotificationManager.class);
            manager.notify(NOTIFICATION, notification(result, false));
        } catch (Exception error) {
            String message = "Batch stopped: " + errorMessage(error);
            NotificationManager manager = getSystemService(NotificationManager.class);
            manager.notify(NOTIFICATION, notification(message, false));
        } finally {
            stopForeground(false);
            stopSelf(startId);
            worker = null;
        }
    }

    private File compress(String format, Uri item, String name, SortedMap<String, Uri> siblings,
            InputStaging.Progress onCopy, MainActivity.CompressionProgress onProgress) throws IOException {
        boolean cd = "chd-cd".equals(format);
        boolean sevenz = "7z".equals(format);
        File folder = Files.createTempDirectory(getCacheDir().toPath(), "rom-input-").toFile();
        File staged = null;
        boolean encoded = false;
        try {
            File input = sevenz ? folder : localFile(folder, cd || "zip".equals(format) ? name : "source.iso");
            InputStaging.copy(getContentResolver(), item, sevenz ? localFile(folder, name) : input, name, format, onCopy);
            if (cd) {
                String tracks = MainActivity.cueFiles(input.getAbsolutePath());
                check(tracks);
                for (String track : tracks.split("\n")) {
                    Uri trackUri = siblings.get(track);
                    if (trackUri == null) throw new IOException("Missing track: " + track);
                    InputStaging.copy(getContentResolver(), trackUri, localFile(folder, track), track, format, onCopy);
                }
            }
            staged = File.createTempFile("rom-result-", ".tmp", getCacheDir());
            if (!staged.delete()) throw new IOException("Could not reserve the output path.");
            check(MainActivity.encodeRom(format, input.getAbsolutePath(), staged.getAbsolutePath(), onProgress));
            encoded = true;
            return staged;
        } finally {
            if (!encoded && staged != null) staged.delete();
            File[] files = folder.listFiles();
            if (files != null) for (File file : files) file.delete();
            folder.delete();
        }
    }

    private SortedMap<String, Uri> folderEntries(Uri folder) throws IOException {
        SortedMap<String, Uri> files = new TreeMap<>();
        Uri children = DocumentsContract.buildChildDocumentsUriUsingTree(folder, DocumentsContract.getTreeDocumentId(folder));
        String[] fields = {DocumentsContract.Document.COLUMN_DOCUMENT_ID, DocumentsContract.Document.COLUMN_DISPLAY_NAME};
        try (Cursor cursor = getContentResolver().query(children, fields, null, null, null)) {
            if (cursor == null) throw new IOException("Could not open the selected folder.");
            while (cursor.moveToNext()) files.put(cursor.getString(1),
                DocumentsContract.buildDocumentUriUsingTree(folder, cursor.getString(0)));
        }
        return files;
    }

    private String name(Uri uri) throws IOException {
        try (Cursor cursor = getContentResolver().query(uri,
                new String[]{OpenableColumns.DISPLAY_NAME}, null, null, null)) {
            if (cursor != null && cursor.moveToFirst() && cursor.getString(0) != null) return cursor.getString(0);
        }
        throw new IOException("Could not read the selected filename.");
    }

    private void writeOutput(File file, Uri uri) throws IOException {
        ContentResolver resolver = getContentResolver();
        try (OutputStream stream = resolver.openOutputStream(uri, "wt")) {
            if (stream == null) throw new IOException("The storage provider could not write the file.");
            Files.copy(file.toPath(), stream);
            stream.flush();
        }
    }

    private void deleteDocument(Uri uri) {
        try { DocumentsContract.deleteDocument(getContentResolver(), uri); }
        catch (Exception ignored) { }
    }

    private static void validateInput(String format, String name) throws IOException {
        if (!"chd-cd".equals(format) && !"zip".equals(format) && !"7z".equals(format)
                && !name.toLowerCase(Locale.ROOT).endsWith(".iso")) {
            throw new IOException("Choose an ISO for this conversion.");
        }
    }

    private static File localFile(File folder, String name) throws IOException {
        if (name.isEmpty() || ".".equals(name) || "..".equals(name)
                || name.indexOf('/') >= 0 || name.indexOf(92) >= 0) {
            throw new IOException("Unsupported filename: " + name);
        }
        return new File(folder, name);
    }

    private static String outputFilename(String format, String name) {
        int dot = name.lastIndexOf('.');
        String stem = dot > 0 ? name.substring(0, dot) : name;
        return stem + "." + (format.startsWith("chd") ? "chd" : format);
    }

    private static String reserveName(String name, Set<String> used) {
        int extension = name.lastIndexOf('.');
        String candidate = name;
        for (int suffix = 2; !used.add(candidate.toLowerCase(Locale.ROOT)); suffix++) {
            candidate = name.substring(0, extension) + " (" + suffix + ")" + name.substring(extension);
        }
        return candidate;
    }

    private void update(String message, int progress, boolean indeterminate) {
        Notification.Builder builder = notificationBuilder(message, true)
            .setProgress(MainActivity.PROGRESS_MAX, progress, indeterminate);
        getSystemService(NotificationManager.class).notify(NOTIFICATION, builder.build());
    }

    private Notification notification(String message, boolean ongoing) {
        return notificationBuilder(message, ongoing).build();
    }

    private Notification.Builder notificationBuilder(String message, boolean ongoing) {
        Notification.Builder builder = Build.VERSION.SDK_INT >= 26
            ? new Notification.Builder(this, CHANNEL) : new Notification.Builder(this);
        return builder.setSmallIcon(android.R.drawable.stat_sys_download)
            .setContentTitle("AutoComp batch compression")
            .setContentText(message)
            .setStyle(new Notification.BigTextStyle().bigText(message))
            .setOngoing(ongoing)
            .setOnlyAlertOnce(true)
            .setCategory(Notification.CATEGORY_PROGRESS);
    }

    private static String errorMessage(Exception error) {
        return error.getMessage() == null ? error.toString() : error.getMessage();
    }

    private static void check(String message) throws IOException {
        if (message.startsWith("error: ")) throw new IOException(message.substring(7));
    }

    @Override public IBinder onBind(Intent intent) { return null; }
}
