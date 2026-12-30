package com.romcomp.app;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.Service;
import android.content.Context;
import android.content.Intent;
import android.net.Uri;
import android.os.IBinder;
import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;

/** Runs queued batches in the foreground, one after another. */
public final class RomsBatchService extends Service {
    private static final String CHANNEL = "rom_batch";
    private static final int PROGRESS_NOTIFICATION = 41;
    private static final String RESULT_TAG = "batch_result";
    private static final String EXTRA_FORMAT = "format";
    private static final String EXTRA_ITEMS = "items";
    private static final String EXTRA_CUE = "cue";
    private static final String EXTRA_DESTINATION = "destination";
    private final ExecutorService batches = Executors.newSingleThreadExecutor();

    static void start(Context context, String format, List<Uri> items, Uri cueFolder, Uri destination) {
        Intent intent = new Intent(context, RomsBatchService.class);
        intent.putExtra(EXTRA_FORMAT, format);
        intent.putParcelableArrayListExtra(EXTRA_ITEMS, new ArrayList<>(items));
        if (cueFolder != null) intent.putExtra(EXTRA_CUE, cueFolder);
        intent.putExtra(EXTRA_DESTINATION, destination);
        context.startForegroundService(intent);
    }

    @Override public void onCreate() {
        super.onCreate();
        NotificationManager manager = getSystemService(NotificationManager.class);
        manager.createNotificationChannel(new NotificationChannel(CHANNEL, "Batch compression",
            NotificationManager.IMPORTANCE_LOW));
    }

    @Override public int onStartCommand(Intent intent, int flags, int startId) {
        // Android stops the app if a foreground start does not show a notification, even for a bad request.
        startForeground(PROGRESS_NOTIFICATION, notification("Starting batch…", true));
        String format = intent.getStringExtra(EXTRA_FORMAT);
        ArrayList<Uri> items = intent.getParcelableArrayListExtra(EXTRA_ITEMS);
        Uri cueFolder = intent.getParcelableExtra(EXTRA_CUE);
        Uri destination = intent.getParcelableExtra(EXTRA_DESTINATION);
        batches.execute(() -> {
            if (items != null && destination != null && format != null) {
                runBatch(format, items, cueFolder, destination, startId);
            }
            // Start IDs arrive in queue order, so only the last queued batch stops the service.
            stopSelf(startId);
        });
        return START_NOT_STICKY;
    }

    @Override public void onDestroy() {
        batches.shutdown();
        super.onDestroy();
    }

    private void runBatch(String format, List<Uri> items, Uri cueFolder, Uri destination, int startId) {
        String message;
        try {
            BatchRunner.Result result = new BatchRunner(this, new BatchRunner.Listener() {
                @Override public void onStage(String message) { update(message, 0, true); }
                @Override public void onCopy(String message, long copied, long total) {
                    update(message, InputStaging.barValue(copied, total), total <= 0);
                }
                @Override public void onCompress(String message, int barValue) { update(message, barValue, false); }
            }).run(format, items, cueFolder, destination);
            message = "Saved " + result.saved + " of " + items.size() + " files"
                + (result.failed == 0 ? "." : "; " + result.failed + " failed: " + String.join("; ", result.failures));
        } catch (Exception error) {
            message = "Batch stopped: " + ProgressText.error(error);
        }
        // Each batch keeps its own result, which the progress of a later batch must not replace.
        getSystemService(NotificationManager.class).notify(RESULT_TAG, startId, notification(message, false));
    }

    private void update(String message, int progress, boolean indeterminate) {
        Notification.Builder builder = notificationBuilder(message, true)
            .setProgress(ProgressText.MAX, progress, indeterminate);
        getSystemService(NotificationManager.class).notify(PROGRESS_NOTIFICATION, builder.build());
    }

    private Notification notification(String message, boolean ongoing) {
        return notificationBuilder(message, ongoing).build();
    }

    private Notification.Builder notificationBuilder(String message, boolean ongoing) {
        return new Notification.Builder(this, CHANNEL).setSmallIcon(android.R.drawable.stat_sys_download)
            .setContentTitle("ArchComp batch compression")
            .setContentText(message)
            .setStyle(new Notification.BigTextStyle().bigText(message))
            .setOngoing(ongoing)
            .setOnlyAlertOnce(true)
            .setCategory(Notification.CATEGORY_PROGRESS);
    }

    @Override public IBinder onBind(Intent intent) { return null; }
}
