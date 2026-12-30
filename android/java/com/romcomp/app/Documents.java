package com.romcomp.app;

import android.content.ContentResolver;
import android.database.Cursor;
import android.net.Uri;
import android.provider.DocumentsContract;
import android.provider.DocumentsContract.Document;
import android.provider.OpenableColumns;
import java.io.File;
import java.io.IOException;
import java.io.OutputStream;
import java.nio.file.Files;
import java.util.SortedMap;
import java.util.TreeMap;

/** Storage Access Framework operations. */
final class Documents {
    private Documents() {}

    static String name(ContentResolver resolver, Uri uri) throws IOException {
        try (Cursor cursor = resolver.query(uri, new String[]{OpenableColumns.DISPLAY_NAME}, null, null, null)) {
            if (cursor != null && cursor.moveToFirst() && cursor.getString(0) != null) return cursor.getString(0);
        }
        throw new IOException("Could not read the selected filename.");
    }

    static SortedMap<String, Uri> children(ContentResolver resolver, Uri tree, boolean includeDirectories)
            throws IOException {
        SortedMap<String, Uri> files = new TreeMap<>();
        Uri children = DocumentsContract.buildChildDocumentsUriUsingTree(tree, DocumentsContract.getTreeDocumentId(tree));
        String[] fields = {Document.COLUMN_DOCUMENT_ID, Document.COLUMN_DISPLAY_NAME, Document.COLUMN_MIME_TYPE};
        try (Cursor cursor = resolver.query(children, fields, null, null, null)) {
            if (cursor == null) throw new IOException("Could not open the selected folder.");
            while (cursor.moveToNext()) {
                if (cursor.getString(1) == null) continue;
                if (includeDirectories || !Document.MIME_TYPE_DIR.equals(cursor.getString(2))) {
                    files.put(cursor.getString(1), DocumentsContract.buildDocumentUriUsingTree(tree, cursor.getString(0)));
                }
            }
        }
        return files;
    }

    static void write(ContentResolver resolver, File file, Uri uri) throws IOException {
        try (OutputStream stream = resolver.openOutputStream(uri, "wt")) {
            if (stream == null) throw new IOException("The storage provider could not write the file.");
            Files.copy(file.toPath(), stream);
            stream.flush();
        }
    }

    static void deleteQuietly(ContentResolver resolver, Uri uri) {
        try {
            DocumentsContract.deleteDocument(resolver, uri);
        } catch (Exception ignored) {
            // Some providers allow writing but do not allow deleting failed outputs.
        }
    }
}
