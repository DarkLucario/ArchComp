package com.romcomp.app;

import android.Manifest;
import android.app.Activity;
import android.app.AlertDialog;
import android.app.NotificationManager;
import android.content.ClipData;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.net.Uri;
import android.os.Bundle;
import android.os.Build;
import android.view.Gravity;
import android.view.View;
import android.view.WindowManager;
import android.widget.ArrayAdapter;
import android.widget.Button;
import android.widget.FrameLayout;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.ProgressBar;
import android.widget.ScrollView;
import android.widget.Spinner;
import android.widget.TextView;
import java.io.File;
import java.io.IOException;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collections;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Locale;
import java.util.Set;
import java.util.SortedMap;
import java.util.TreeMap;

/** The single screen: picks inputs, shows progress, and saves results. */
public final class MainActivity extends Activity {
    private static final int PICK_FILE = 1;
    private static final int PICK_CUE_FOLDER = 2;
    private static final int SAVE = 3;
    private static final int PICK_BATCH_FILES = 4;
    private static final int PICK_BATCH_CUE_FOLDER = 5;
    private static final int PICK_BATCH_OUTPUT = 6;
    private static final int PICK_BG_BATCH_FILES = 7;
    private static final int PICK_BG_BATCH_CUE_FOLDER = 8;
    private static final int PICK_BG_BATCH_OUTPUT = 9;
    private static final int REQUEST_NOTIFICATIONS = 10;

    private Spinner formats;
    private TextView status;
    private ProgressBar progress;
    private Button choose;
    private Button batch;
    private Button backgroundBatch;
    private Button save;
    private Button discard;
    private boolean busy;
    private String pickedFormat;
    private File pending;
    private String outputName;
    private ArrayList<Uri> batchFiles;
    private Uri batchCueFolder;
    private boolean batchInBackground;

    @Override public void onCreate(Bundle state) {
        super.onCreate(state);
        buildLayout();
        if (state != null) restoreState(state);
        refresh();
    }

    private void buildLayout() {
        ScrollView scroll = new ScrollView(this);
        scroll.setFillViewport(true);
        scroll.setBackgroundColor(UiStyle.WINDOW);
        LinearLayout content = new LinearLayout(this);
        content.setOrientation(LinearLayout.VERTICAL);
        content.setGravity(Gravity.CENTER_VERTICAL);
        content.setPadding(dp(20), dp(20), dp(20), dp(20));
        content.setBackgroundColor(UiStyle.WINDOW);
        scroll.addView(content);
        setContentView(scroll);

        LinearLayout brand = new LinearLayout(this);
        brand.setGravity(Gravity.CENTER);
        ImageView logo = new ImageView(this);
        logo.setImageResource(getApplicationInfo().icon);
        logo.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_NO);
        LinearLayout.LayoutParams iconSize = new LinearLayout.LayoutParams(dp(48), dp(48));
        iconSize.setMarginEnd(dp(8));
        brand.addView(logo, iconSize);
        TextView title = new TextView(this);
        title.setText(getApplicationInfo().loadLabel(getPackageManager()));
        title.setTextSize(24);
        title.setTextColor(UiStyle.TEXT);
        if (Build.VERSION.SDK_INT >= 28) title.setAccessibilityHeading(true);
        brand.addView(title);
        content.addView(brand, controlLayout(0));
        View divider = new View(this);
        divider.setBackgroundColor(UiStyle.DIVIDER);
        content.addView(divider, new LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT, dp(1)));
        TextView label = new TextView(this);
        label.setText("Console / format");
        label.setTextColor(UiStyle.MUTED_TEXT);
        label.setPadding(0, dp(12), 0, dp(4));
        content.addView(label);
        FrameLayout formatControl = new FrameLayout(this);
        formats = new Spinner(this, Spinner.MODE_DROPDOWN);
        formats.setMinimumHeight(dp(48));
        formats.setId(View.generateViewId());
        label.setLabelFor(formats.getId());
        ArrayAdapter<Conversion> adapter = new ArrayAdapter<>(
            this, android.R.layout.simple_spinner_item, Conversion.values());
        adapter.setDropDownViewResource(android.R.layout.simple_spinner_dropdown_item);
        formats.setAdapter(adapter);
        UiStyle.styleSpinner(formats, formatControl);
        formatControl.addView(formats, new FrameLayout.LayoutParams(
            FrameLayout.LayoutParams.MATCH_PARENT, FrameLayout.LayoutParams.WRAP_CONTENT));
        content.addView(formatControl, controlLayout(0));
        choose = addButton(content, "Choose input", this::chooseInput);
        batch = addButton(content, "Batch compress", this::chooseBatch);
        backgroundBatch = addButton(content, "Background batch", () -> chooseBatch(true));
        progress = new ProgressBar(this, null, android.R.attr.progressBarStyleHorizontal);
        progress.setMax(ProgressText.MAX);
        progress.setIndeterminate(true);
        UiStyle.styleProgress(progress);
        content.addView(progress, controlLayout(8));
        status = new TextView(this);
        status.setPadding(0, dp(12), 0, dp(12));
        status.setTextSize(16);
        status.setTextColor(UiStyle.MUTED_TEXT);
        status.setAccessibilityLiveRegion(View.ACCESSIBILITY_LIVE_REGION_POLITE);
        status.setText("Choose a ROM or disc image. Source files stay in place.");
        content.addView(status);
        save = addButton(content, "Save compressed file", this::chooseOutput);
        discard = addButton(content, "Discard staged output", this::discardPending);
    }

    private void restoreState(Bundle state) {
        pickedFormat = state.getString("pickedFormat");
        formats.setSelection(Conversion.restore(state).ordinal());
        batchFiles = state.getParcelableArrayList("batchFiles");
        batchCueFolder = state.getParcelable("batchCueFolder");
        batchInBackground = state.getBoolean("batchInBackground");
        outputName = state.getString("outputName");
        String path = state.getString("pending");
        if (path != null && new File(path).isFile()) {
            pending = new File(path);
            status.setText("Ready to save " + outputName);
        }
    }

    @Override protected void onSaveInstanceState(Bundle state) {
        super.onSaveInstanceState(state);
        state.putString("pickedFormat", pickedFormat);
        state.putString("conversionSelection", selectedConversion().name());
        state.putParcelableArrayList("batchFiles", batchFiles);
        state.putParcelable("batchCueFolder", batchCueFolder);
        state.putBoolean("batchInBackground", batchInBackground);
        state.putString("outputName", outputName);
        if (pending != null) state.putString("pending", pending.getAbsolutePath());
    }

    private Button addButton(LinearLayout parent, String label, Runnable action) {
        Button button = new Button(this);
        button.setText(label);
        UiStyle.styleButton(button);
        button.setOnClickListener(view -> action.run());
        parent.addView(button, controlLayout(0));
        return button;
    }

    private int dp(int value) {
        return UiStyle.dp(this, value);
    }

    private LinearLayout.LayoutParams controlLayout(int topMargin) {
        LinearLayout.LayoutParams params = new LinearLayout.LayoutParams(
            LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT);
        params.topMargin = dp(topMargin);
        params.bottomMargin = dp(8);
        return params;
    }

    private void refresh() {
        choose.setEnabled(!busy && pending == null);
        batch.setEnabled(!busy && pending == null);
        backgroundBatch.setEnabled(!busy && pending == null);
        formats.setEnabled(!busy && pending == null);
        save.setVisibility(pending != null && !busy ? View.VISIBLE : View.GONE);
        discard.setVisibility(pending != null && !busy ? View.VISIBLE : View.GONE);
        progress.setVisibility(busy || pending != null ? View.VISIBLE : View.GONE);
        if (!busy && pending != null) {
            progress.setIndeterminate(false);
            progress.setProgress(ProgressText.MAX);
        }
        if (busy) getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
        else getWindow().clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
    }

    private void discardPending() {
        if (pending != null) pending.delete();
        pending = null;
        status.setText("Choose a ROM or disc image.");
        refresh();
    }

    private void chooseInput() {
        pickedFormat = selectedConversion().format;
        if ("chd-cd".equals(pickedFormat)) {
            startActivityForResult(new Intent(Intent.ACTION_OPEN_DOCUMENT_TREE), PICK_CUE_FOLDER);
        } else {
            chooseFiles(PICK_FILE, "7z".equals(pickedFormat));
        }
    }

    private Conversion selectedConversion() {
        Conversion conversion = (Conversion) formats.getSelectedItem();
        return conversion == null ? Conversion.PSP : conversion;
    }

    private void chooseBatch() {
        chooseBatch(false);
    }

    private void chooseBatch(boolean background) {
        if (background && Build.VERSION.SDK_INT >= 33
                && checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) {
            requestPermissions(new String[]{Manifest.permission.POST_NOTIFICATIONS}, REQUEST_NOTIFICATIONS);
            return;
        }
        selectBatchInputs(background);
    }

    @Override public void onRequestPermissionsResult(int request, String[] permissions, int[] results) {
        super.onRequestPermissionsResult(request, permissions, results);
        if (request == REQUEST_NOTIFICATIONS) selectBatchInputs(true);
    }

    private void selectBatchInputs(boolean background) {
        batchInBackground = background;
        pickedFormat = selectedConversion().format;
        if ("chd-cd".equals(pickedFormat)) {
            status.setText("Choose a folder containing the CUE files and their tracks.");
            startActivityForResult(new Intent(Intent.ACTION_OPEN_DOCUMENT_TREE),
                background ? PICK_BG_BATCH_CUE_FOLDER : PICK_BATCH_CUE_FOLDER);
        } else {
            status.setText("Select the files to compress.");
            chooseFiles(background ? PICK_BG_BATCH_FILES : PICK_BATCH_FILES, true);
        }
    }

    private void chooseFiles(int request, boolean multiple) {
        Intent intent = new Intent(Intent.ACTION_OPEN_DOCUMENT);
        intent.setType("*/*");
        intent.addCategory(Intent.CATEGORY_OPENABLE);
        intent.putExtra(Intent.EXTRA_ALLOW_MULTIPLE, multiple);
        startActivityForResult(intent, request);
    }

    private static ArrayList<Uri> selectedFiles(Intent data) {
        Set<Uri> files = new LinkedHashSet<>();
        ClipData clip = data.getClipData();
        if (clip != null) {
            for (int i = 0; i < clip.getItemCount(); i++) {
                Uri uri = clip.getItemAt(i).getUri();
                if (uri != null) files.add(uri);
            }
        }
        if (data.getData() != null) files.add(data.getData());
        return new ArrayList<>(files);
    }

    private void chooseBatchOutput(ArrayList<Uri> files, Uri cueFolder) {
        if (files.isEmpty()) {
            status.setText("Choose at least one input file.");
            return;
        }
        batchFiles = files;
        batchCueFolder = cueFolder;
        status.setText("Choose where to save " + files.size() + " compressed files.");
        Intent intent = new Intent(Intent.ACTION_OPEN_DOCUMENT_TREE);
        intent.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION | Intent.FLAG_GRANT_WRITE_URI_PERMISSION);
        startActivityForResult(intent, batchInBackground ? PICK_BG_BATCH_OUTPUT : PICK_BATCH_OUTPUT);
    }

    private void chooseOutput() {
        Intent intent = new Intent(Intent.ACTION_CREATE_DOCUMENT);
        intent.addCategory(Intent.CATEGORY_OPENABLE);
        intent.setType("application/octet-stream");
        intent.putExtra(Intent.EXTRA_TITLE, outputName);
        startActivityForResult(intent, SAVE);
    }

    @Override protected void onActivityResult(int request, int result, Intent data) {
        super.onActivityResult(request, result, data);
        if (result != RESULT_OK || data == null) {
            if ((request >= PICK_BATCH_FILES && request <= PICK_BATCH_OUTPUT)
                    || (request >= PICK_BG_BATCH_FILES && request <= PICK_BG_BATCH_OUTPUT)) {
                batchFiles = null;
                batchCueFolder = null;
                status.setText("Batch selection canceled.");
            }
            return;
        }
        Uri uri = data.getData();
        if (uri != null && (request == PICK_BATCH_CUE_FOLDER || request == PICK_BG_BATCH_CUE_FOLDER
                || request == PICK_BATCH_OUTPUT || request == PICK_BG_BATCH_OUTPUT)) {
            persistGrant(uri, data.getFlags());
        }
        if (request == PICK_BATCH_FILES || request == PICK_BG_BATCH_FILES) {
            for (Uri selected : selectedFiles(data)) persistGrant(selected, data.getFlags());
        }
        switch (request) {
            case PICK_FILE:
                try {
                    if ("7z".equals(pickedFormat)) {
                        List<Uri> items = selectedFiles(data);
                        if (!items.isEmpty()) startConversion(items, Documents.name(getContentResolver(), items.get(0)), new TreeMap<>());
                    } else if (uri != null) {
                        startConversion(uri, Documents.name(getContentResolver(), uri), new TreeMap<>());
                    }
                } catch (IOException error) {
                    status.setText(error.getMessage());
                }
                break;
            case PICK_CUE_FOLDER:
                if (uri != null) pickCue(uri, false);
                break;
            case SAVE:
                if (uri != null && pending != null) saveTo(uri);
                break;
            case PICK_BATCH_FILES:
            case PICK_BG_BATCH_FILES:
                chooseBatchOutput(selectedFiles(data), null);
                break;
            case PICK_BATCH_CUE_FOLDER:
            case PICK_BG_BATCH_CUE_FOLDER:
                if (uri != null) pickCue(uri, true);
                break;
            case PICK_BATCH_OUTPUT:
            case PICK_BG_BATCH_OUTPUT:
                if (uri != null && batchFiles != null) startBatch(uri, batchFiles, batchCueFolder);
                batchFiles = null;
                batchCueFolder = null;
                break;
            default:
                break;
        }
    }

    private void persistGrant(Uri uri, int flags) {
        try {
            getContentResolver().takePersistableUriPermission(uri,
                flags & (Intent.FLAG_GRANT_READ_URI_PERMISSION | Intent.FLAG_GRANT_WRITE_URI_PERMISSION));
        } catch (SecurityException ignored) {
            // Providers without persistable grants remain usable while the app stays open.
        }
    }

    private void pickCue(Uri folder, boolean multiple) {
        busy = true;
        showUnmeasuredStage("Reading folder.");
        refresh();
        new Thread(() -> {
            try {
                SortedMap<String, Uri> files = Documents.children(getContentResolver(), folder, false);
                String[] cues = files.keySet().stream().filter(file -> file.toLowerCase(Locale.ROOT).endsWith(".cue"))
                    .toArray(String[]::new);
                runOnUiThread(() -> {
                    busy = false;
                    refresh();
                    if (isDestroyed()) return;
                    status.setText(cues.length == 0 ? "No CUE files found in this folder." : "Choose CUE files to compress.");
                    if (cues.length == 0) return;
                    AlertDialog.Builder dialog = new AlertDialog.Builder(this);
                    if (multiple) {
                        boolean[] selected = new boolean[cues.length];
                        Arrays.fill(selected, true);
                        dialog.setTitle("Select CUE files")
                            .setMultiChoiceItems(cues, selected, (d, index, checked) -> selected[index] = checked)
                            .setNegativeButton("Cancel", null)
                            .setPositiveButton("Choose output folder", (d, button) -> {
                                ArrayList<Uri> inputs = new ArrayList<>();
                                for (int i = 0; i < cues.length; i++) if (selected[i]) inputs.add(files.get(cues[i]));
                                chooseBatchOutput(inputs, folder);
                            });
                    } else {
                        dialog.setTitle("Select a CUE file")
                            .setItems(cues, (d, index) -> startConversion(files.get(cues[index]), cues[index], files));
                    }
                    UiStyle.showDialog(dialog);
                });
            } catch (Exception error) {
                fail(error);
            }
        }, "rom-folder").start();
    }

    private void startConversion(Uri uri, String name, SortedMap<String, Uri> siblings) {
        startConversion(Collections.singletonList(uri), name, siblings);
    }

    private void startConversion(List<Uri> items, String name, SortedMap<String, Uri> siblings) {
        String format = pickedFormat;
        try {
            FileNames.validateInput(format, name);
        } catch (IOException error) {
            status.setText(error.getMessage());
            return;
        }
        if (items.size() > 128) {
            status.setText("Choose up to 128 ROMs for one 7z archive.");
            return;
        }
        outputName = FileNames.output(format, items.size() > 1 ? "ROMs" : name);
        busy = true;
        showUnmeasuredStage("Preparing " + name + ".");
        refresh();
        new Thread(() -> {
            try {
                RomCompressor.Staged staged = new RomCompressor(getApplicationContext()).compress(format, items, name, siblings,
                    (file, copied, total) -> showCopy(InputStaging.status(file, copied, total), copied, total),
                    (pass, passes, done, total) -> showCompression(
                        ProgressText.status(name, pass, passes, done, total),
                        ProgressText.barValue(pass, passes, done, total)));
                runOnUiThread(() -> {
                    if (isDestroyed()) {
                        // No screen is left to save or discard this file.
                        staged.file.delete();
                        return;
                    }
                    pending = staged.file;
                    busy = false;
                    if (staged.inputBytes == 0) {
                        status.setText("Ready to save " + outputName);
                    } else {
                        double saved = 100.0 * (1.0 - staged.file.length() / (double) staged.inputBytes);
                        status.setText(String.format(Locale.getDefault(), saved >= 0 ? "%.1f%% smaller. Ready to save." :
                            "%.1f%% larger. Ready to save.", Math.abs(saved)));
                    }
                    refresh();
                });
            } catch (Exception error) {
                fail(error);
            }
        }, "rom-encode").start();
    }

    private void showCompression(String message, int barValue) {
        runOnUiThread(() -> {
            progress.setIndeterminate(false);
            progress.setProgress(barValue);
            status.setText(message);
        });
    }

    private void showCopy(String message, long copied, long total) {
        runOnUiThread(() -> {
            progress.setIndeterminate(total <= 0);
            if (total > 0) progress.setProgress(InputStaging.barValue(copied, total));
            status.setText(message);
        });
    }

    private void showUnmeasuredStage(String message) {
        progress.setIndeterminate(true);
        status.setText(message);
    }

    private void startBatch(Uri destination, List<Uri> items, Uri cueFolder) {
        String format = pickedFormat;
        if (batchInBackground) {
            try {
                RomsBatchService.start(this, format, items, cueFolder, destination);
                status.setText(getSystemService(NotificationManager.class).areNotificationsEnabled()
                    ? "Background batch started. See notifications for progress."
                    : "Background batch started. Enable AutoComp notifications to see progress.");
                batchInBackground = false;
            } catch (Exception error) {
                status.setText(ProgressText.error(error));
            }
            return;
        }
        busy = true;
        showUnmeasuredStage("Preparing batch.");
        refresh();
        BatchRunner runner = new BatchRunner(getApplicationContext(), new BatchRunner.Listener() {
            @Override public void onStage(String message) { runOnUiThread(() -> showUnmeasuredStage(message)); }
            @Override public void onCopy(String message, long copied, long total) { showCopy(message, copied, total); }
            @Override public void onCompress(String message, int barValue) { showCompression(message, barValue); }
        });
        new Thread(() -> {
            try {
                BatchRunner.Result result = runner.run(format, items, cueFolder, destination);
                runOnUiThread(() -> showBatchResult(result, items.size()));
            } catch (Exception error) {
                fail(error);
            }
        }, "rom-batch").start();
    }

    private void showBatchResult(BatchRunner.Result result, int count) {
        finishWork();
        status.setText("Saved " + result.saved + " of " + count + " files."
            + (result.failed == 0 ? "" : " " + result.failed + " failed."));
        // A dialog needs a live window, and the user can close this screen during a batch.
        if (result.failed == 0 || isDestroyed()) return;
        String details = String.join("\n\n", result.failures);
        int unlisted = result.failed - result.failures.size();
        if (unlisted > 0) details += "\n\n" + unlisted + " more failed.";
        UiStyle.showDialog(new AlertDialog.Builder(this).setTitle("Batch results")
            .setMessage(details).setPositiveButton("OK", null));
    }

    private void saveTo(Uri uri) {
        File file = pending;
        busy = true;
        showUnmeasuredStage("Saving " + outputName + "…");
        refresh();
        new Thread(() -> {
            try {
                Documents.write(getContentResolver(), file, uri);
                file.delete();
                runOnUiThread(() -> {
                    pending = null;
                    busy = false;
                    status.setText("Saved " + outputName);
                    refresh();
                });
            } catch (Exception error) {
                Documents.deleteQuietly(getContentResolver(), uri);
                fail(error);
            }
        }, "rom-save").start();
    }

    private void finishWork() {
        busy = false;
        progress.setIndeterminate(true);
        refresh();
    }

    private void fail(Exception error) {
        runOnUiThread(() -> {
            finishWork();
            status.setText(ProgressText.error(error));
        });
    }
}
