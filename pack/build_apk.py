#!/usr/bin/env python3
"""Package libapkx.so into a signed APK without the Android SDK.

Writes a binary AndroidManifest.xml, a minimal resources.arsc (launcher icon),
zips with alignment and signs with APK Signature Scheme v2.
"""
import hashlib, io, os, struct, sys, zipfile, datetime

PKG = "org.archcomp.archbox"
LABEL = "ArchComp"
VERSION_CODE = 30
VERSION_NAME = "1.0.0"
MIN_SDK, TARGET_SDK = 30, 34
LIB = "arcbox"

HERE = os.path.dirname(os.path.abspath(__file__))

# ------------------------------------------------------------------ string pool

def string_pool(strings, utf8=False):
    flags = 0x100 if utf8 else 0
    data = bytearray()
    offsets = []
    for s in strings:
        offsets.append(len(data))
        if utf8:
            b = s.encode("utf-8")
            def ln(n):
                return bytes([n]) if n < 0x80 else bytes([0x80 | (n >> 8), n & 0xFF])
            data += ln(len(s)) + ln(len(b)) + b + b"\0"
        else:
            u = s.encode("utf-16-le")
            n = len(u) // 2
            assert n < 0x8000
            data += struct.pack("<H", n) + u + b"\0\0"
    while len(data) % 4:
        data += b"\0"
    header_size = 28
    strings_start = header_size + 4 * len(strings)
    size = strings_start + len(data)
    out = struct.pack("<HHIIIIII", 0x0001, header_size, size, len(strings), 0, flags, strings_start, 0)
    out += b"".join(struct.pack("<I", o) for o in offsets) + bytes(data)
    return out

# ------------------------------------------------------------------ binary XML

ANDROID_NS = "http://schemas.android.com/apk/res/android"
ATTR_IDS = {
    "theme": 0x01010000, "label": 0x01010001, "icon": 0x01010002, "name": 0x01010003,
    "hasCode": 0x0101000c, "exported": 0x01010010, "launchMode": 0x0101001d,
    "configChanges": 0x0101001f, "value": 0x01010024, "minSdkVersion": 0x0101020c,
    "versionCode": 0x0101021b, "versionName": 0x0101021c, "windowSoftInputMode": 0x0101022b,
    "targetSdkVersion": 0x01010270, "mimeType": 0x01010026, "scheme": 0x01010027, "maxSdkVersion": 0x01010271,
}
T_REF, T_STRING, T_DEC, T_HEX, T_BOOL = 0x01, 0x03, 0x10, 0x11, 0x12

def E(tag, attrs, children=()):
    return (tag, attrs, list(children))

def A(name, typ, val, ns=True):
    return (name, typ, val, ns)

def compile_xml(root):
    # gather strings: attribute names with ids first (resource map order)
    attr_names = []
    others = []
    def walk(e):
        tag, attrs, ch = e
        for (n, t, v, ns) in attrs:
            if ns and n in ATTR_IDS:
                if n not in attr_names:
                    attr_names.append(n)
            elif n not in others:
                others.append(n)
            if t == T_STRING and v not in others:
                others.append(v)
        if tag not in others:
            others.append(tag)
        for c in ch:
            walk(c)
    walk(root)
    attr_names.sort(key=lambda n: ATTR_IDS[n])
    others += ["android", ANDROID_NS]
    strings = attr_names + [s for s in others if s not in attr_names]
    idx = {s: i for i, s in enumerate(strings)}

    chunks = [string_pool(strings)]
    rmap = b"".join(struct.pack("<I", ATTR_IDS[n]) for n in attr_names)
    chunks.append(struct.pack("<HHI", 0x0180, 8, 8 + len(rmap)) + rmap)
    ns_body = struct.pack("<II", idx["android"], idx[ANDROID_NS])
    def node(typ, body, ext):
        hdr = struct.pack("<HHIII", typ, 16, 16 + len(body) + len(ext), 1, 0xFFFFFFFF)
        return hdr + body + ext
    chunks.append(node(0x0100, b"", ns_body))

    def emit(e):
        tag, attrs, ch = e
        def key(a):
            n, t, v, ns = a
            return (ATTR_IDS.get(n, 0xFFFFFFFF) if ns else 0xFFFFFFFF, n)
        attrs = sorted(attrs, key=key)
        ab = b""
        for (n, t, v, ns) in attrs:
            nsi = idx[ANDROID_NS] if ns else 0xFFFFFFFF
            if t == T_STRING:
                raw, data = idx[v], idx[v]
            elif t == T_BOOL:
                raw, data = 0xFFFFFFFF, 0xFFFFFFFF if v else 0
            else:
                raw, data = 0xFFFFFFFF, v & 0xFFFFFFFF
            ab += struct.pack("<IIIHBBI", nsi, idx[n], raw, 8, 0, t, data)
        ext = struct.pack("<IIHHHHHH", 0xFFFFFFFF, idx[tag], 20, 20, len(attrs), 0, 0, 0) + ab
        chunks.append(node(0x0102, b"", ext))
        for c in ch:
            emit(c)
        chunks.append(node(0x0103, b"", struct.pack("<II", 0xFFFFFFFF, idx[tag])))
    emit(root)
    chunks.append(node(0x0101, b"", ns_body))
    body = b"".join(chunks)
    return struct.pack("<HHI", 0x0003, 8, 8 + len(body)) + body

def manifest():
    cfg = 0x0080 | 0x0020 | 0x0010 | 0x0400 | 0x0800 | 0x0100 | 0x0200 | 0x1000 | 0x0040 | 0x0004 | 0x2000 | 0x0008 | 0x0001 | 0x0002 | 0x40000000
    return E("manifest", [A("versionCode", T_DEC, VERSION_CODE), A("versionName", T_STRING, VERSION_NAME), A("package", T_STRING, PKG, ns=False)], [
            E("uses-sdk", [A("minSdkVersion", T_DEC, MIN_SDK), A("targetSdkVersion", T_DEC, TARGET_SDK)]),
            E("uses-permission", [A("name", T_STRING, "android.permission.MANAGE_EXTERNAL_STORAGE")]),
            E("uses-permission", [A("name", T_STRING, "android.permission.READ_EXTERNAL_STORAGE"), A("maxSdkVersion", T_DEC, 32)]),
            E("uses-permission", [A("name", T_STRING, "android.permission.WRITE_EXTERNAL_STORAGE"), A("maxSdkVersion", T_DEC, 29)]),
            E("uses-permission", [A("name", T_STRING, "android.permission.REQUEST_INSTALL_PACKAGES")]),
            E("uses-permission", [A("name", T_STRING, "android.permission.REQUEST_DELETE_PACKAGES")]),
            E("uses-permission", [A("name", T_STRING, "android.permission.QUERY_ALL_PACKAGES")]),
            E("application", [
                A("label", T_STRING, LABEL), A("icon", T_REF, 0x7F010000), A("hasCode", T_BOOL, True),
                A("theme", T_REF, 0x01030006),  # @android:style/Theme.NoTitleBar
            ], [
                E("activity", [
                    A("name", T_STRING, "org.archcomp.archbox.ArchBoxActivity"), A("label", T_STRING, LABEL),
                    A("exported", T_BOOL, True), A("configChanges", T_HEX, cfg), A("launchMode", T_DEC, 2),
                    A("windowSoftInputMode", T_HEX, 0x10),
                ], [
                    E("meta-data", [A("name", T_STRING, "android.app.lib_name"), A("value", T_STRING, LIB)]),
                    E("intent-filter", [], [
                        E("action", [A("name", T_STRING, "android.intent.action.MAIN")]),
                        E("category", [A("name", T_STRING, "android.intent.category.LAUNCHER")]),
                    ]),
                    E("intent-filter", [], [
                        E("action", [A("name", T_STRING, "android.intent.action.VIEW")]),
                        E("category", [A("name", T_STRING, "android.intent.category.DEFAULT")]),
                        E("data", [A("scheme", T_STRING, "content")]),
                        E("data", [A("scheme", T_STRING, "file")]),
                        E("data", [A("mimeType", T_STRING, "application/zip")]),
                        E("data", [A("mimeType", T_STRING, "application/x-zip-compressed")]),
                        E("data", [A("mimeType", T_STRING, "application/x-7z-compressed")]),
                        E("data", [A("mimeType", T_STRING, "application/x-tar")]),
                        E("data", [A("mimeType", T_STRING, "application/gzip")]),
                        E("data", [A("mimeType", T_STRING, "application/x-gzip")]),
                        E("data", [A("mimeType", T_STRING, "application/x-compressed-tar")]),
                        E("data", [A("mimeType", T_STRING, "application/x-bzip2")]),
                        E("data", [A("mimeType", T_STRING, "application/x-xz")]),
                        E("data", [A("mimeType", T_STRING, "application/zstd")]),
                        E("data", [A("mimeType", T_STRING, "application/x-lz4")]),
                        E("data", [A("mimeType", T_STRING, "application/java-archive")]),
                        E("data", [A("mimeType", T_STRING, "application/vnd.rar")]),
                        E("data", [A("mimeType", T_STRING, "application/x-rar-compressed")]),
                        E("data", [A("mimeType", T_STRING, "application/x-rar")]),
                        E("data", [A("mimeType", T_STRING, "application/x-iso9660-image")]),
                        E("data", [A("mimeType", T_STRING, "application/vnd.ms-cab-compressed")]),
                        E("data", [A("mimeType", T_STRING, "application/x-arj")]),
                        E("data", [A("mimeType", T_STRING, "application/x-lzh-compressed")]),
                        E("data", [A("mimeType", T_STRING, "application/x-lha")]),
                        E("data", [A("mimeType", T_STRING, "application/x-cpio")]),
                        E("data", [A("mimeType", T_STRING, "application/vnd.debian.binary-package")]),
                        E("data", [A("mimeType", T_STRING, "application/x-rpm")]),
                        E("data", [A("mimeType", T_STRING, "application/x-xar")]),
                        E("data", [A("mimeType", T_STRING, "application/x-ms-wim")]),
                        E("data", [A("mimeType", T_STRING, "application/vnd.ms-htmlhelp")]),
                        E("data", [A("mimeType", T_STRING, "application/x-apple-diskimage")]),
                        E("data", [A("mimeType", T_STRING, "application/x-lzip")]),
                        E("data", [A("mimeType", T_STRING, "application/x-compress")]),
                        E("data", [A("mimeType", T_STRING, "application/x-lzma")]),
                        E("data", [A("mimeType", T_STRING, "application/vnd.android.package-archive")]),
                    ]),
                ]),
            ]),
        ])

# ------------------------------------------------------------------ resources.arsc

ICON_PATH = "res/mipmap-xxxhdpi-v4/ic_launcher.png"

def arsc():
    values = string_pool([ICON_PATH], utf8=True)
    types = string_pool(["mipmap"], utf8=True)
    keys = string_pool(["ic_launcher"], utf8=True)
    spec = struct.pack("<HHIBBHI", 0x0202, 16, 16 + 4, 1, 0, 0, 1) + struct.pack("<I", 0x0100)
    config = struct.pack("<I", 64) + bytes(60)
    config = bytearray(config)
    struct.pack_into("<H", config, 14, 640)  # density (offset: size4 imsi4 locale4 orient1 touch1 -> 14)
    struct.pack_into("<H", config, 24, 4)    # sdkVersion v4 (size4 imsi4 locale4 screenType4 input4 screenSize4 -> 24)
    entry = struct.pack("<HHI", 8, 0, 0) + struct.pack("<HBBI", 8, 0, T_STRING, 0)
    hdr_size = 20 + 64
    entries_start = hdr_size + 4
    typ = struct.pack("<HHIBBHII", 0x0201, hdr_size, entries_start + len(entry), 1, 0, 0, 1, entries_start) + bytes(config) + struct.pack("<I", 0) + entry
    name = PKG.encode("utf-16-le").ljust(256, b"\0")
    pkg_hdr = 288
    type_off = pkg_hdr
    key_off = pkg_hdr + len(types)
    body = types + keys + spec + typ
    pkg = struct.pack("<HHII", 0x0200, pkg_hdr, pkg_hdr + len(body), 0x7F) + name + struct.pack("<IIIII", type_off, 1, key_off, 1, 0) + body
    content = values + pkg
    return struct.pack("<HHII", 0x0002, 12, 12 + len(content), 1) + content

# ------------------------------------------------------------------ icon

def icon_png():
    """Launcher icon: pack/archboxlogo.png on a white rounded tile."""
    from PIL import Image, ImageDraw, ImageOps
    here = os.path.dirname(os.path.abspath(__file__))
    logo = Image.open(os.path.join(here, "archboxlogo.png")).convert("RGB")
    mask = ImageOps.invert(logo.convert("L")).point(lambda v: 255 if v > 40 else 0)
    logo = logo.crop(mask.getbbox())
    S = 768
    tile = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    m = Image.new("L", (S, S), 0)
    ImageDraw.Draw(m).rounded_rectangle([S * 0.03, S * 0.03, S * 0.97, S * 0.97], radius=S * 0.12, fill=255)
    tile.paste((255, 255, 255, 255), (0, 0), m)
    tw = int(S * 0.70)
    th = int(logo.height * tw / logo.width)
    logo = logo.resize((tw, th), Image.LANCZOS)
    tile.paste(logo, ((S - tw) // 2, (S - th) // 2 + int(S * 0.01)))
    tile.putalpha(Image.composite(tile.getchannel("A"), Image.new("L", (S, S), 0), m))
    im = tile.resize((192, 192), Image.LANCZOS)
    b = io.BytesIO()
    im.save(b, "PNG", optimize=True)
    return b.getvalue()

# ------------------------------------------------------------------ zip with alignment

def write_zip(path, files):
    """files: list of (name, bytes, compress, align)"""
    with zipfile.ZipFile(path, "w") as z:
        for name, data, compress, align in files:
            zi = zipfile.ZipInfo(name, date_time=(2026, 1, 1, 0, 0, 0))
            zi.create_system = 0
            if compress:
                zi.compress_type = zipfile.ZIP_DEFLATED
            else:
                zi.compress_type = zipfile.ZIP_STORED
                off = z.fp.tell() + 30 + len(name.encode())
                pad = (-(off + 4)) % align if align > 1 else 0
                zi.extra = struct.pack("<HH", 0xD935, pad) + bytes(pad) if align > 1 else b""
            z.writestr(zi, data)

# ------------------------------------------------------------------ v2 signing

def load_or_make_key():
    from cryptography import x509
    from cryptography.x509.oid import NameOID
    from cryptography.hazmat.primitives import hashes, serialization
    from cryptography.hazmat.primitives.asymmetric import rsa
    signing = os.environ.get("ARCHBOX_SIGNING_DIR", os.path.join(os.environ.get("LOCALAPPDATA", os.path.expanduser("~/.local/share")), "ArchComp", "signing"))
    os.makedirs(signing, exist_ok=True)
    kp, cp = os.path.join(signing, "release-key.pem"), os.path.join(signing, "release-cert.pem")
    if os.path.exists(kp):
        key = serialization.load_pem_private_key(open(kp, "rb").read(), None)
        cert = x509.load_pem_x509_certificate(open(cp, "rb").read())
        return key, cert
    key = rsa.generate_private_key(public_exponent=65537, key_size=2048)
    name = x509.Name([x509.NameAttribute(NameOID.COMMON_NAME, "ArchComp (Rust)")])
    now = datetime.datetime(2026, 1, 1)
    cert = (x509.CertificateBuilder().subject_name(name).issuer_name(name).public_key(key.public_key())
            .serial_number(x509.random_serial_number()).not_valid_before(now)
            .not_valid_after(now + datetime.timedelta(days=365 * 30)).sign(key, hashes.SHA256()))
    open(kp, "wb").write(key.private_bytes(serialization.Encoding.PEM, serialization.PrivateFormat.PKCS8, serialization.NoEncryption()))
    open(cp, "wb").write(cert.public_bytes(serialization.Encoding.PEM))
    return key, cert

def lp(b):
    return struct.pack("<I", len(b)) + b

def sign_v2(path):
    from cryptography.hazmat.primitives import hashes, serialization
    from cryptography.hazmat.primitives.asymmetric import padding
    key, cert = load_or_make_key()
    data = open(path, "rb").read()
    eocd = data.rfind(b"PK\x05\x06")
    cd_off = struct.unpack_from("<I", data, eocd + 16)[0]
    cd_size = struct.unpack_from("<I", data, eocd + 12)[0]
    entries, cd, eo = data[:cd_off], data[cd_off:cd_off + cd_size], data[eocd:]

    def chunks_digest(parts):
        digs = []
        for p in parts:
            for i in range(0, len(p), 1 << 20):
                c = p[i:i + (1 << 20)]
                digs.append(hashlib.sha256(b"\xa5" + struct.pack("<I", len(c)) + c).digest())
        return hashlib.sha256(b"\x5a" + struct.pack("<I", len(digs)) + b"".join(digs)).digest()

    eo_for_digest = bytearray(eo)
    struct.pack_into("<I", eo_for_digest, 16, cd_off)
    digest = chunks_digest([entries, cd, bytes(eo_for_digest)])
    ALG = 0x0103
    cert_der = cert.public_bytes(serialization.Encoding.DER)
    signed_data = lp(lp(struct.pack("<I", ALG) + lp(digest))) + lp(lp(cert_der)) + lp(b"")
    sig = key.sign(signed_data, padding.PKCS1v15(), hashes.SHA256())
    pub = key.public_key().public_bytes(serialization.Encoding.DER, serialization.PublicFormat.SubjectPublicKeyInfo)
    signer = lp(signed_data) + lp(lp(struct.pack("<I", ALG) + lp(sig))) + lp(pub)
    v2 = lp(lp(signer))
    pair = struct.pack("<QI", 4 + len(v2), 0x7109871A) + v2
    size = len(pair) + 8 + 16
    block = struct.pack("<Q", size) + pair + struct.pack("<Q", size) + b"APK Sig Block 42"
    new_eo = bytearray(eo)
    struct.pack_into("<I", new_eo, 16, cd_off + len(block))
    open(path, "wb").write(entries + block + cd + bytes(new_eo))

def prepare_android(so, directory):
    from pathlib import Path
    from shutil import copyfile, copytree
    from xml.etree import ElementTree as ET

    def element(node):
        tag, attributes, children = node
        result = ET.Element(tag)
        for name, kind, value, android in attributes:
            if name == "configChanges":
                value = ("mcc|mnc|locale|touchscreen|keyboard|keyboardHidden|navigation|"
                         "orientation|screenLayout|uiMode|screenSize|smallestScreenSize|"
                         "density|layoutDirection|fontScale")
            elif name == "windowSoftInputMode":
                value = "adjustResize"
            elif name == "launchMode":
                value = "singleTask"
            elif name == "theme":
                value = "@android:style/Theme.NoTitleBar"
            elif name == "icon":
                value = "@mipmap/ic_launcher"
            elif kind == T_BOOL:
                value = str(value).lower()
            result.set(f"{{{ANDROID_NS}}}{name}" if android else name, str(value))
        result.extend(element(child) for child in children)
        return result

    ET.register_namespace("android", ANDROID_NS)
    root = element(manifest())
    for key in ("package", f"{{{ANDROID_NS}}}versionCode", f"{{{ANDROID_NS}}}versionName"):
        del root.attrib[key]
    root.remove(root.find("uses-sdk"))
    root.insert(0, element(E("uses-permission", [A("name", T_STRING, "android.permission.INTERNET")])))
    directory = Path(directory)
    icon = directory / ICON_PATH
    icon.parent.mkdir(parents=True, exist_ok=True)
    icon.write_bytes(icon_png())
    native = directory / "jniLibs" / "arm64-v8a" / f"lib{LIB}.so"
    native.parent.mkdir(parents=True, exist_ok=True)
    copyfile(so, native)
    copytree(Path(HERE).parent / "assets" / "licenses", directory / "assets" / "licenses", dirs_exist_ok=True)
    ET.ElementTree(root).write(directory / "AndroidManifest.xml", encoding="utf-8", xml_declaration=True)


def main():
    so, out = sys.argv[1], sys.argv[2]
    files = [
        ("AndroidManifest.xml", compile_xml(manifest()), True, 1),
        ("resources.arsc", arsc(), False, 4),
        ("classes.dex", open(os.path.join(HERE,"classes.dex"),"rb").read(), True, 1),
        (ICON_PATH, icon_png(), False, 4),
        (f"lib/arm64-v8a/lib{LIB}.so", open(so, "rb").read(), False, 16384),
    ]
    license_dir = os.path.join(HERE, "..", "assets", "licenses")
    if os.path.isdir(license_dir):
        for name in sorted(os.listdir(license_dir)):
            with open(os.path.join(license_dir, name), "rb") as license_file:
                files.append(("assets/licenses/" + name, license_file.read(), True, 1))
    write_zip(out, files)
    sign_v2(out)
    print("wrote", out, os.path.getsize(out))

if __name__ == "__main__":
    if len(sys.argv) == 4 and sys.argv[1] == "--prepare-android":
        prepare_android(sys.argv[2], sys.argv[3])
    elif len(sys.argv) == 3 and sys.argv[1] == "--sign-android":
        sign_v2(sys.argv[2])
    else:
        main()
