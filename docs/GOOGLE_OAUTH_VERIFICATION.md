# ArchComp Google OAuth verification

## Current build

ArchComp is a native Android file and archive manager. The Android OAuth client matches the app package and release certificate. The Drive integration talks directly to Google Drive from the device. The development setup last observed was in Testing.

## Scope explanations for review

| Scope | User action and reason |
| --- | --- |
| `https://www.googleapis.com/auth/drive.readonly` | **Connect Google Drive** lets the user navigate their existing My Drive folders in ArchComp, see file and folder information, and open or download files they choose. Full-folder browsing requires access to existing files beyond the subset individually shared with the app. |
| `https://www.googleapis.com/auth/drive.file` | **Paste** a local file into Drive. ArchComp requests file-creation permission on this path and creates files from the local files the user chose. |
| `https://www.googleapis.com/auth/drive` | Existing-item management requests this scope separately. It enables the user's chosen rename, move, copy, or Trash operation on an existing item selected from the Drive browser, including items created outside ArchComp. |

## Demo recording

Use a dedicated test account and disposable sample files. Show the consent screen and the matching action for each request, with the consent screen in English.

1. Open ArchComp and show that local storage is available before connecting Google Drive.
2. Connect Drive, show the read-only consent, browse an existing folder, and download a sample archive.
3. Copy a local test file, paste it into Drive, show the upload consent, and show the resulting file.
4. Select a sample file created outside ArchComp, show the file-management consent, and demonstrate rename or move to Trash. Use only a disposable file.
5. Disconnect Drive and show the local file pane. Upload the recording as an unlisted video accessible to Google reviewers.

## Submission items

- Public ArchComp homepage and privacy policy on the same domain. The project owner or editor must verify domain ownership in Google Search Console.
- Branding information and a support address on the consent screen.
- All three scopes declared under Data Access and an accessible demo link.
- Production OAuth configuration, then submit the application and scope explanations in Verification Center. Google decides scope eligibility and whether further evidence or a security assessment is required.

[Google restricted-scope verification](https://developers.google.com/identity/protocols/oauth2/production-readiness/restricted-scope-verification) · [Google Cloud submission steps](https://support.google.com/cloud/answer/13461325)
