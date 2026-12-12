package org.archcomp.archbox;

import android.app.NativeActivity;
import android.content.Intent;
import android.net.Uri;
import com.google.android.gms.auth.api.identity.AuthorizationRequest;
import com.google.android.gms.auth.api.identity.AuthorizationResult;
import com.google.android.gms.auth.api.identity.Identity;
import com.google.android.gms.common.api.Scope;
import com.google.android.gms.tasks.Tasks;
import java.io.BufferedReader;
import java.io.InputStreamReader;
import java.io.FilterInputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.net.HttpURLConnection;
import java.net.URL;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collections;
import java.util.concurrent.TimeUnit;
import java.lang.reflect.InvocationHandler;
import java.lang.reflect.Method;
import org.json.JSONArray;
import org.json.JSONObject;

public final class ArchBoxActivity extends NativeActivity implements InvocationHandler {
    private static final int DRIVE_REQUEST = 4102;
    private static final int DRIVE_UPLOAD_REQUEST = 4103;
    private static final int DRIVE_MANAGE_REQUEST = 4104;
    private static final String DRIVE_MANAGE_SCOPE = "https://www.googleapis.com/auth/drive";
    private volatile String manageToken;
    private static final String DRIVE_UPLOAD_SCOPE = "https://www.googleapis.com/auth/drive.file";
    private volatile String uploadToken;
    private static final String DRIVE_SCOPE = "https://www.googleapis.com/auth/drive.readonly";
    private static final String DRIVE_API = "https://www.googleapis.com/drive/v3";
    private static final String DRIVE_FILES = DRIVE_API + "/files";
    private String driveChangesToken;
    private String driveRootId;
    private volatile int driveSession;
    private int feedSession = -1;
    private volatile String driveEvent = "";

    private native void onFolderResult(int requestCode, int resultCode, Intent data);

    @Override
    protected void onActivityResult(int requestCode, int resultCode, Intent data) {
        if (requestCode == 4101) {
            onFolderResult(requestCode, resultCode, data);
        } else if (requestCode == DRIVE_REQUEST || requestCode == DRIVE_UPLOAD_REQUEST || requestCode == DRIVE_MANAGE_REQUEST) {
            if (resultCode != RESULT_OK || data == null) {
                driveEvent = "Google Drive connection canceled.";
                return;
            }
            try {
                AuthorizationResult result = Identity.getAuthorizationClient(this).getAuthorizationResultFromIntent(data);
                acceptDriveAuthorization(requestCode, result);
            } catch (Exception error) {
                driveEvent = "Google Drive authorization failed.";
            }
        } else {
            super.onActivityResult(requestCode, resultCode, data);
        }
    }

    @Override
    public native Object invoke(Object proxy, Method method, Object[] args);

    private AuthorizationRequest driveRequest() {
        return AuthorizationRequest.builder().setRequestedScopes(Collections.singletonList(new Scope(DRIVE_SCOPE))).build();
    }

    public boolean driveConnected() {
        return getPreferences(MODE_PRIVATE).getBoolean("drive_connected", false);
    }

    public void disconnectDrive() {
        uploadToken = null;
        manageToken = null;
        driveSession++;
        getPreferences(MODE_PRIVATE).edit().remove("drive_connected").apply();
    }

    public synchronized String takeDriveEvent() {
        String event = driveEvent;
        driveEvent = "";
        return event;
    }

    private void acceptDrive(AuthorizationResult result) {
        if (result.getAccessToken() == null || !result.getGrantedScopes().contains(DRIVE_SCOPE)) {
            driveEvent = "Google Drive read access was not granted.";
            return;
        }
        driveSession++;
        getPreferences(MODE_PRIVATE).edit().putBoolean("drive_connected", true).apply();
        driveEvent = "connected";
    }

    private void acceptDriveUpload(AuthorizationResult result) {
        if (result.getAccessToken() == null || !result.getGrantedScopes().containsAll(
                Arrays.asList(DRIVE_SCOPE, DRIVE_UPLOAD_SCOPE))) {
            driveEvent = "Google Drive upload access was not granted.";
            return;
        }
        uploadToken = result.getAccessToken();
        driveEvent = "upload-ready";
    }

    public void connectDrive() {
        authorizeDrive(DRIVE_REQUEST);
    }

    public void connectDriveUpload() {
        uploadToken = null;
        authorizeDrive(DRIVE_UPLOAD_REQUEST);
    }

    public void connectDriveManage() {
        manageToken = null;
        authorizeDrive(DRIVE_MANAGE_REQUEST);
    }

    private void acceptDriveAuthorization(int requestCode, AuthorizationResult result) {
        if (requestCode == DRIVE_MANAGE_REQUEST) {
            if (result.getAccessToken() == null || !result.getGrantedScopes().contains(DRIVE_MANAGE_SCOPE)) {
                driveEvent = "Google Drive file management access was not granted.";
                return;
            }
            manageToken = result.getAccessToken();
            driveEvent = "manage-ready";
        } else if (requestCode == DRIVE_UPLOAD_REQUEST) {
            acceptDriveUpload(result);
        } else {
            acceptDrive(result);
        }
    }

    private void authorizeDrive(int requestCode) {
        AuthorizationRequest request;
        if (requestCode == DRIVE_MANAGE_REQUEST) {
            request = AuthorizationRequest.builder().setRequestedScopes(Collections.singletonList(new Scope(DRIVE_MANAGE_SCOPE))).build();
        } else if (requestCode == DRIVE_UPLOAD_REQUEST) {
            request = AuthorizationRequest.builder().setRequestedScopes(Arrays.asList(new Scope(DRIVE_SCOPE), new Scope(DRIVE_UPLOAD_SCOPE))).build();
        } else {
            request = driveRequest();
        }
        runOnUiThread(() -> Identity.getAuthorizationClient(this).authorize(request)
            .addOnSuccessListener(result -> {
                if (!result.hasResolution()) {
                    acceptDriveAuthorization(requestCode, result);
                    return;
                }
                try {
                    startIntentSenderForResult(result.getPendingIntent().getIntentSender(), requestCode, null, 0, 0, 0);
                } catch (Exception error) {
                    driveEvent = "Could not open Google Drive sign-in.";
                }
            })
            .addOnFailureListener(error -> driveEvent = "Google Drive authorization failed."));
    }

    private HttpURLConnection driveConnection(String url) throws Exception {
        if (!driveConnected()) throw new IllegalStateException("Google Drive is disconnected.");
        AuthorizationResult result = Tasks.await(
            Identity.getAuthorizationClient(this).authorize(driveRequest()), 30, TimeUnit.SECONDS);
        if (result.hasResolution() || result.getAccessToken() == null || !result.getGrantedScopes().contains(DRIVE_SCOPE)) {
            throw new IllegalStateException("Reconnect Google Drive in Settings.");
        }
        return driveConnection(url, result.getAccessToken());
    }

    private HttpURLConnection driveConnection(String url, String token) throws IOException {
        HttpURLConnection connection = (HttpURLConnection) new URL(url).openConnection();
        connection.setConnectTimeout(15000);
        connection.setReadTimeout(30000);
        connection.setInstanceFollowRedirects(false);
        connection.setRequestProperty("Authorization", "Bearer " + token);
        return connection;
    }

    private JSONObject driveJson(String url) throws Exception {
        return readDriveJson(driveConnection(url));
    }

    private JSONObject readDriveJson(HttpURLConnection connection) throws Exception {
        try (BufferedReader reader = new BufferedReader(new InputStreamReader(connection.getInputStream(), StandardCharsets.UTF_8))) {
            StringBuilder body = new StringBuilder();
            String line;
            while ((line = reader.readLine()) != null) body.append(line);
            return new JSONObject(body.toString());
        } finally {
            connection.disconnect();
        }
    }

    // Establish the cursor before a listing can enter the cache.
    private synchronized void ensureDriveChanges() throws Exception {
        if (feedSession != driveSession) {
            driveChangesToken = null;
            driveRootId = null;
            feedSession = driveSession;
        }
        if (driveChangesToken == null) {
            driveChangesToken = driveJson(DRIVE_API + "/changes/startPageToken").getString("startPageToken");
        }
    }

    public String[] checkDriveChanges(boolean includeQuota) throws Exception {
        int session = driveSession;
        ensureDriveChanges();
        String root = driveRootId;
        if (root == null) {
            root = driveJson(DRIVE_FILES + "/root?fields=id").getString("id");
        }
        String token = driveChangesToken;
        ArrayList<String> changes = new ArrayList<>();
        do {
            Uri url = Uri.parse(DRIVE_API + "/changes").buildUpon()
                .appendQueryParameter("pageToken", token)
                .appendQueryParameter("fields", "nextPageToken,newStartPageToken,changes(fileId,file(parents))")
                .build();
            JSONObject response = driveJson(url.toString());
            JSONArray entries = response.optJSONArray("changes");
            for (int i = 0; entries != null && i < entries.length(); i++) {
                JSONObject entry = entries.getJSONObject(i);
                StringBuilder record = new StringBuilder(entry.getString("fileId"));
                JSONObject file = entry.optJSONObject("file");
                JSONArray parents = file == null ? null : file.optJSONArray("parents");
                for (int j = 0; parents != null && j < parents.length(); j++) {
                    record.append('\n').append(parents.getString(j));
                }
                changes.add(record.toString());
            }
            token = response.optString("nextPageToken");
            if (token.isEmpty()) {
                token = response.getString("newStartPageToken");
                break;
            }
        } while (true);
        String quota = "";
        if (includeQuota || !changes.isEmpty()) {
            try {
                JSONObject storage = driveJson(DRIVE_API + "/about?fields=storageQuota").getJSONObject("storageQuota");
                quota = storage.optString("usage") + "\n" + storage.optString("limit");
            } catch (Exception ignored) {
                // Quota is optional. Listing changes does not depend on it.
            }
        }
        synchronized (this) {
            if (session == driveSession && feedSession == session) {
                driveChangesToken = token;
                driveRootId = root;
            }
        }
        changes.add(0, quota);
        changes.add(0, root);
        return changes.toArray(new String[0]);
    }

    public String[] listDrive(String parent) throws Exception {
        ensureDriveChanges();
        ArrayList<String> files = new ArrayList<>();
        String pageToken = "";
        do {
            Uri.Builder url = Uri.parse(DRIVE_FILES).buildUpon()
                .appendQueryParameter("q", "'" + parent.replace("\\", "\\\\").replace("'", "\\'") + "' in parents and trashed = false")
                .appendQueryParameter("fields", "nextPageToken,files(id,name,mimeType,size)")
                .appendQueryParameter("pageSize", "100");
            if (!pageToken.isEmpty()) url.appendQueryParameter("pageToken", pageToken);
            HttpURLConnection connection = driveConnection(url.toString());
            try (BufferedReader reader = new BufferedReader(new InputStreamReader(connection.getInputStream(), StandardCharsets.UTF_8))) {
                StringBuilder body = new StringBuilder();
                String line;
                while ((line = reader.readLine()) != null) body.append(line);
                JSONObject response = new JSONObject(body.toString());
                JSONArray entries = response.getJSONArray("files");
                for (int i = 0; i < entries.length(); i++) {
                    JSONObject entry = entries.getJSONObject(i);
                    files.add(entry.getString("id"));
                    files.add(entry.getString("name"));
                    files.add(entry.getString("mimeType"));
                    files.add(entry.optString("size", "0"));
                }
                pageToken = response.optString("nextPageToken");
            } finally {
                connection.disconnect();
            }
        } while (!pageToken.isEmpty());
        return files.toArray(new String[0]);
    }

    public InputStream openDriveDownload(String id) throws IOException {
        HttpURLConnection connection;
        try {
            connection = driveConnection(DRIVE_FILES + "/" + Uri.encode(id) + "?alt=media");
        } catch (Exception error) {
            throw new IOException("Could not connect to Google Drive", error);
        }
        try {
            return new FilterInputStream(connection.getInputStream()) {
                @Override
                public void close() throws IOException {
                    try {
                        super.close();
                    } finally {
                        connection.disconnect();
                    }
                }
            };
        } catch (IOException error) {
            connection.disconnect();
            throw error;
        }
    }

    public final class DriveUpload {
        private final HttpURLConnection connection;
        private final OutputStream stream;
        private final String fileId;
        private final String token;
        private final long size;

        private DriveUpload(HttpURLConnection connection, long size, String mime, String fileId, String token) throws IOException {
            this.connection = connection;
            this.size = size;
            this.fileId = fileId;
            this.token = token;
            connection.setRequestMethod("PUT");
            connection.setDoOutput(true);
            connection.setRequestProperty("Content-Type", mime);
            connection.setFixedLengthStreamingMode(size);
            try {
                stream = connection.getOutputStream();
            } catch (IOException error) {
                connection.disconnect();
                throw new IOException("Could not start the Drive upload.");
            }
        }

        public void write(byte[] bytes, int count) throws IOException {
            try {
                stream.write(bytes, 0, count);
            } catch (IOException error) {
                throw new IOException("The Drive upload connection was interrupted.");
            }
        }

        public int finish() {
            try {
                stream.close();
                return connection.getResponseCode();
            } catch (IOException error) {
                return -1;
            }
        }

        public boolean confirmed() {
            try {
                JSONObject file = readDriveJson(driveConnection(
                    DRIVE_FILES + "/" + Uri.encode(fileId) + "?fields=size,trashed", token));
                return !file.optBoolean("trashed") && file.optLong("size", -1) == size;
            } catch (Exception error) {
                return false;
            }
        }

        public void close() {
            connection.disconnect();
        }
    }

    public DriveUpload openDriveUpload(String root, String parent, String name, String mime, long size) throws Exception {
        String token = uploadToken;
        if (!driveConnected() || token == null) throw new IOException("Allow Google Drive upload access first.");
        String authorizedRoot = readDriveJson(driveConnection(DRIVE_FILES + "/root?fields=id", token)).getString("id");
        if (!authorizedRoot.equals(root)) throw new IOException("Use the same Google account for browsing and uploading.");

        String fileId = readDriveJson(driveConnection(DRIVE_FILES + "/generateIds?count=1&space=drive", token))
            .getJSONArray("ids").getString(0);
        byte[] metadata = new JSONObject().put("id", fileId).put("name", name)
            .put("parents", new JSONArray().put(parent)).toString().getBytes(StandardCharsets.UTF_8);
        HttpURLConnection session = driveConnection(
            "https://www.googleapis.com/upload/drive/v3/files?uploadType=resumable", token);
        String location;
        try {
            session.setRequestMethod("POST");
            session.setRequestProperty("Content-Type", "application/json; charset=UTF-8");
            session.setRequestProperty("X-Upload-Content-Type", mime);
            session.setRequestProperty("X-Upload-Content-Length", Long.toString(size));
            session.setDoOutput(true);
            session.setFixedLengthStreamingMode(metadata.length);
            try (OutputStream output = session.getOutputStream()) { output.write(metadata); }
            int status = session.getResponseCode();
            if (status < 200 || status >= 300) throw new IOException("Drive rejected the upload destination (HTTP " + status + ").");
            location = session.getHeaderField("Location");
        } finally {
            session.disconnect();
        }
        if (location == null) throw new IOException("Drive did not provide an upload session.");
        URL target = new URL(location);
        if (!"https".equals(target.getProtocol()) || !"www.googleapis.com".equals(target.getHost())
                || !target.getPath().startsWith("/upload/drive/")) {
            throw new IOException("Drive provided an invalid upload session.");
        }
        return new DriveUpload(driveConnection(location, token), size, mime, fileId, token);
    }


    public void checkDriveManageAccount(String root) throws Exception {
        String token = manageToken;
        if (!driveConnected() || token == null) throw new IOException("Allow Google Drive file management first.");
        String authorizedRoot = readDriveJson(driveConnection(DRIVE_FILES + "/root?fields=id", token)).getString("id");
        if (!authorizedRoot.equals(root)) throw new IOException("Use the same Google account for browsing and file management.");
    }

    public int changeDriveItem(String operation, String id, String name, String source, String parent) throws Exception {
        String token = manageToken;
        if (!driveConnected() || token == null) throw new IOException("Google Drive is disconnected.");
        String url = DRIVE_FILES + "/" + Uri.encode(id);
        String method = "PATCH";
        JSONObject metadata = new JSONObject();
        switch (operation) {
            case "trash":
                metadata.put("trashed", true);
                break;
            case "rename":
                metadata.put("name", name);
                break;
            case "new-folder":
            case "new-file":
                url = DRIVE_FILES;
                method = "POST";
                metadata.put("name", name).put("parents", new JSONArray().put(parent));
                metadata.put("mimeType", operation.equals("new-folder")
                    ? "application/vnd.google-apps.folder" : "application/octet-stream");
                break;
            case "copy":
                url += "/copy";
                method = "POST";
                metadata.put("name", name).put("parents", new JSONArray().put(parent));
                break;
            case "move":
                url = Uri.parse(url).buildUpon().appendQueryParameter("addParents", parent)
                    .appendQueryParameter("removeParents", source).build().toString();
                break;
            default:
                throw new IllegalArgumentException("Unsupported Google Drive operation.");
        }
        byte[] body = metadata.toString().getBytes(StandardCharsets.UTF_8);
        HttpURLConnection connection = driveConnection(url, token);
        try {
            connection.setRequestMethod(method);
            connection.setRequestProperty("Content-Type", "application/json; charset=UTF-8");
            connection.setDoOutput(true);
            connection.setFixedLengthStreamingMode(body.length);
            try (OutputStream output = connection.getOutputStream()) { output.write(body); }
            return connection.getResponseCode();
        } finally {
            connection.disconnect();
        }
    }

}
