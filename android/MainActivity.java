package com.romcomp.app;

import android.Manifest;
import android.app.Activity;
import android.app.AlertDialog;
import android.app.NotificationManager;
import android.content.ContentResolver;
import android.content.ClipData;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.database.Cursor;
import android.net.Uri;
import android.os.Bundle;
import android.os.Build;
import android.provider.DocumentsContract;
import android.provider.OpenableColumns;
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
import java.io.OutputStream;
import java.nio.file.Files;
import java.util.ArrayList;
import java.util.Collections;
import java.util.HashSet;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Locale;
import java.util.Set;
import java.util.SortedMap;
import java.util.TreeMap;

public final class MainActivity extends Activity {
    static { System.loadLibrary("rom_compressor"); }

    interface CompressionProgress {
        void onProgress(int pass, int passes, long done, long total);
    }

    static final int PROGRESS_MAX = 1000;

    static native String encodeRom(String format, String input, String output, CompressionProgress progress);
    static native String cueFiles(String input);

    static int progressValue(int pass, int passes, long done, long total) {
        double fraction = total > 0 ? done / (double) total : 1;
        return (int) Math.min(PROGRESS_MAX - 1, (pass - 1 + fraction) * PROGRESS_MAX / passes);
    }

    static String compressionStatus(String label, int pass, int passes, long done, long total) {
        String phase = pass > passes ? "Storing" : total <= 0 ? "Finishing" : "Compressing";
        return phase + " " + label + " · " + String.format(Locale.getDefault(),
            "%.1f%%", progressValue(pass, passes, done, total) / 10.0);
    }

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

    private enum Conversion {
        PSP("PSP · ISO → CSO", "cso"),
        PLAYSTATION("PlayStation 1 · CUE + BIN → CHD", "chd-cd"),
        PLAYSTATION_2_CD("PlayStation 2 CD · CUE + BIN → CHD", "chd-cd"),
        PLAYSTATION_2_DVD("PlayStation 2 DVD · ISO → CHD", "chd-dvd"),
        SEGA_CD("Sega CD · CUE + BIN → CHD", "chd-cd"),
        SATURN("Sega Saturn · CUE + BIN → CHD", "chd-cd"),
        GAMECUBE("Nintendo GameCube · ISO → RVZ", "rvz"),
        WII("Nintendo Wii · ISO → RVZ", "rvz"),
        ARCADE("Arcade · ROM or ZIP → ZIP", "zip"),
        CARTRIDGE("Cartridge ROM · ROM or ZIP → ZIP", "zip"),
        SOLID_ARCHIVE("ROM collection · Files → solid 7z", "7z"),
        OTHER_CD("Other CD · CUE + BIN → CHD", "chd-cd"),
        OTHER_DVD("Other DVD · ISO → CHD", "chd-dvd");

        private final String label;
        final String format;

        Conversion(String label, String format) {
            this.label = label;
            this.format = format;
        }

        @Override public String toString() { return label; }

        static Conversion restore(Bundle state) {
            String key = state.getString("conversionSelection");
            if (key != null) {
                for (Conversion option : values()) {
                    if (option.name().equals(key)) return option;
                }
            }
            switch (state.getInt("formatSelection", 0)) {
                case 1: return OTHER_DVD;
                case 2: return OTHER_CD;
                case 3: return GAMECUBE;
                case 4: return ARCADE;
                case 5: return SOLID_ARCHIVE;
                default: return PSP;
            }
        }
    }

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
        progress.setMax(PROGRESS_MAX);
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
        if (state != null) {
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
        refresh();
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
            progress.setProgress(PROGRESS_MAX);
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
                        if (!items.isEmpty()) startConversion(items, name(items.get(0)), new TreeMap<>());
                    } else if (uri != null) {
                        startConversion(uri, name(uri), new TreeMap<>());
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

    private String name(Uri uri) throws IOException {
        try (Cursor cursor = getContentResolver().query(uri, new String[]{OpenableColumns.DISPLAY_NAME}, null, null, null)) {
            if (cursor != null && cursor.moveToFirst() && cursor.getString(0) != null) return cursor.getString(0);
        }
        throw new IOException("Could not read the selected filename.");
    }

    private SortedMap<String, Uri> folderEntries(Uri folder, boolean includeDirectories) throws IOException {
        SortedMap<String, Uri> files = new TreeMap<>();
        Uri children = DocumentsContract.buildChildDocumentsUriUsingTree(folder, DocumentsContract.getTreeDocumentId(folder));
        String[] fields = {DocumentsContract.Document.COLUMN_DOCUMENT_ID,
            DocumentsContract.Document.COLUMN_DISPLAY_NAME, DocumentsContract.Document.COLUMN_MIME_TYPE};
        try (Cursor cursor = getContentResolver().query(children, fields, null, null, null)) {
            if (cursor == null) throw new IOException("Could not open the folder.");
            while (cursor.moveToNext()) {
                if (includeDirectories || !DocumentsContract.Document.MIME_TYPE_DIR.equals(cursor.getString(2))) {
                    files.put(cursor.getString(1), DocumentsContract.buildDocumentUriUsingTree(folder, cursor.getString(0)));
                }
            }
        }
        return files;
    }

    private void pickCue(Uri folder, boolean multiple) {
        busy = true;
        showUnmeasuredStage("Reading folder.");
        refresh();
        new Thread(() -> {
            try {
                SortedMap<String, Uri> files = folderEntries(folder, false);
                String[] cues = files.keySet().stream().filter(file -> file.toLowerCase(Locale.ROOT).endsWith(".cue"))
                    .toArray(String[]::new);
                runOnUiThread(() -> {
                    busy = false;
                    refresh();
                    status.setText(cues.length == 0 ? "No CUE files found in this folder." : "Choose CUE files to compress.");
                    if (cues.length == 0) return;
                    AlertDialog.Builder dialog = new AlertDialog.Builder(this);
                    if (multiple) {
                        boolean[] selected = new boolean[cues.length];
                        java.util.Arrays.fill(selected, true);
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
            validateInput(format, name);
        } catch (IOException error) {
            status.setText(error.getMessage());
            return;
        }
        if (items.size() > 128) {
            status.setText("Choose up to 128 ROMs for one 7z archive.");
            return;
        }
        outputName = outputFilename(format, items.size() > 1 ? "ROMs" : name);
        busy = true;
        showUnmeasuredStage("Preparing " + name + ".");
        refresh();
        new Thread(() -> {
            try {
                Staged staged = compress(format, items, name, siblings, trackCopy(""), trackCompression(name));
                runOnUiThread(() -> {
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

    private static void validateInput(String format, String name) throws IOException {
        if (format == null) throw new IOException("Choose a conversion first.");
        if (!"chd-cd".equals(format) && !"zip".equals(format) && !"7z".equals(format)
                && !name.toLowerCase(Locale.ROOT).endsWith(".iso")) {
            throw new IOException("Choose an ISO for this conversion.");
        }
    }

    private static String outputFilename(String format, String name) {
        int dot = name.lastIndexOf('.');
        String stem = dot > 0 ? name.substring(0, dot) : name;
        return stem + "." + (format.startsWith("chd") ? "chd" : format);
    }

    private static final class Staged {
        final File file;
        final long inputBytes;

        Staged(File file, long inputBytes) {
            this.file = file;
            this.inputBytes = inputBytes;
        }
    }

    private Staged compress(String format, List<Uri> items, String name, SortedMap<String, Uri> siblings,
            InputStaging.Progress onCopy, CompressionProgress onProgress) throws IOException {
        boolean cd = "chd-cd".equals(format);
        boolean sevenz = "7z".equals(format);
        File folder = Files.createTempDirectory(getCacheDir().toPath(), "rom-input-").toFile();
        File staged = null;
        boolean encoded = false;
        try {
            File input = sevenz ? folder : localFile(folder, cd || "zip".equals(format) ? name : "source.iso");
            long before = 0;
            if (sevenz) {
                for (Uri item : items) {
                    String filename = name(item);
                    File local = localFile(folder, filename);
                    InputStaging.copy(getContentResolver(), item, local, filename, format, onCopy);
                    before += local.length();
                }
            } else {
                InputStaging.copy(getContentResolver(), items.get(0), input, name, format, onCopy);
                before = input.length();
            }
            if (cd) {
                String tracks = cueFiles(input.getAbsolutePath());
                check(tracks);
                for (String track : tracks.split("\n")) {
                    Uri trackUri = siblings.get(track);
                    if (trackUri == null) throw new IOException("Missing track: " + track);
                    File local = localFile(folder, track);
                    InputStaging.copy(getContentResolver(), trackUri, local, track, format, onCopy);
                    before += local.length();
                }
            }
            staged = File.createTempFile("rom-result-", ".tmp", getCacheDir());
            if (!staged.delete()) throw new IOException("Could not reserve the output path.");
            check(encodeRom(format, input.getAbsolutePath(), staged.getAbsolutePath(), onProgress));
            encoded = true;
            return new Staged(staged, before);
        } finally {
            if (!encoded && staged != null) staged.delete();
            File[] files = folder.listFiles();
            if (files != null) for (File file : files) file.delete();
            folder.delete();
        }
    }

    private static void check(String message) throws IOException {
        if (message.startsWith("error: ")) throw new IOException(message.substring(7));
    }

    private CompressionProgress trackCompression(String label) {
        return (pass, passes, done, total) -> runOnUiThread(() -> {
            progress.setIndeterminate(false);
            progress.setProgress(progressValue(pass, passes, done, total));
            status.setText(compressionStatus(label, pass, passes, done, total));
        });
    }

    private InputStaging.Progress trackCopy(String prefix) {
        return (name, copied, total) -> runOnUiThread(() -> {
            progress.setIndeterminate(total <= 0);
            if (total > 0) progress.setProgress(InputStaging.barValue(copied, total));
            status.setText(prefix + InputStaging.status(name, copied, total));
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
                status.setText(errorMessage(error));
            }
            return;
        }
        busy = true;
        showUnmeasuredStage("Preparing batch.");
        refresh();
        new Thread(() -> {
            try {
                SortedMap<String, Uri> siblings = cueFolder == null ? new TreeMap<>() : folderEntries(cueFolder, false);
                Set<String> usedNames = new HashSet<>();
                for (String existing : folderEntries(destination, true).keySet()) {
                    usedNames.add(existing.toLowerCase(Locale.ROOT));
                }
                Uri outputFolder = DocumentsContract.buildDocumentUriUsingTree(destination,
                    DocumentsContract.getTreeDocumentId(destination));
                int saved = 0;
                List<String> failures = new ArrayList<>();
                for (int i = 0; i < items.size(); i++) {
                    Uri item = items.get(i);
                    int number = i + 1;
                    String label = "File " + number;
                    File staged = null;
                    try {
                        String name = name(item);
                        label = name;
                        validateInput(format, name);
                        String step = number + " of " + items.size() + " · " + name;
                        runOnUiThread(() -> showUnmeasuredStage("Preparing " + step));
                        staged = compress(format, Collections.singletonList(item), name, siblings,
                            trackCopy(number + " of " + items.size() + " · "), trackCompression(step)).file;
                        runOnUiThread(() -> showUnmeasuredStage("Saving " + step));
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
                int complete = saved;
                runOnUiThread(() -> {
                    finishWork();
                    int failed = items.size() - complete;
                    status.setText("Saved " + complete + " of " + items.size() + " files."
                        + (failed == 0 ? "" : " " + failed + " failed."));
                    if (failed > 0) {
                        String details = String.join("\n\n", failures);
                        if (failed > failures.size()) details += "\n\n" + (failed - failures.size()) + " more failed.";
                        UiStyle.showDialog(new AlertDialog.Builder(this).setTitle("Batch results")
                            .setMessage(details).setPositiveButton("OK", null));
                    }
                });
            } catch (Exception error) {
                fail(error);
            }
        }, "rom-batch").start();
    }

    private static String reserveName(String name, Set<String> used) {
        int extension = name.lastIndexOf('.');
        String candidate = name;
        for (int suffix = 2; !used.add(candidate.toLowerCase(Locale.ROOT)); suffix++) {
            candidate = name.substring(0, extension) + " (" + suffix + ")" + name.substring(extension);
        }
        return candidate;
    }

    private static File localFile(File folder, String name) throws IOException {
        if (name.isEmpty() || ".".equals(name) || "..".equals(name)
                || name.indexOf('/') >= 0 || name.indexOf(92) >= 0) {
            throw new IOException("Unsupported filename: " + name);
        }
        return new File(folder, name);
    }

    private void saveTo(Uri uri) {
        File file = pending;
        busy = true;
        showUnmeasuredStage("Saving " + outputName + "…");
        refresh();
        new Thread(() -> {
            try {
                writeOutput(file, uri);
                file.delete();
                runOnUiThread(() -> {
                    pending = null;
                    busy = false;
                    status.setText("Saved " + outputName);
                    refresh();
                });
            } catch (Exception error) {
                deleteDocument(uri);
                fail(error);
            }
        }, "rom-save").start();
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
        try {
            DocumentsContract.deleteDocument(getContentResolver(), uri);
        } catch (Exception ignored) {
            // Some providers allow writing but do not allow deleting failed outputs.
        }
    }

    private void finishWork() {
        busy = false;
        progress.setIndeterminate(true);
        refresh();
    }

    private static String errorMessage(Exception error) {
        return error.getMessage() == null ? error.toString() : error.getMessage();
    }

    private void fail(Exception error) {
        runOnUiThread(() -> {
            finishWork();
            status.setText(errorMessage(error));
        });
    }
}
