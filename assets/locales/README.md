# Offline localization

The locale set matches the 34 configurations (including English/default resources) in the official ZArchiver 1.0.10 ARM64 release. The set was checked using Android SDK resource metadata. No application code or translation text was copied from ZArchiver.

Each locale has 64 core messages and 41 additional setting/action terms. Related labels are composed from these terms. The catalogs are initial translations and should receive native-speaker review. Descriptions and dynamic errors without a translation retain English. User filenames, paths, archive contents, passwords and editable input are never translated.

The `in` Android language alias maps to Indonesian `id`. Chinese scripts/regions map to the Simplified and Traditional catalogs. Arabic, Persian and Uyghur display shaping uses Rust libraries; stored filenames and typed input stay in logical Unicode order.

Sources: https://www.zdevs.ru/en/za/apk.html (locale metadata only). UI translations are stored locally and need no network connection.
