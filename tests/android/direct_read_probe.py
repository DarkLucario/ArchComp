"""Run the isolated Android probe and independently decode its RVZ outputs."""

import argparse
import hashlib
import re
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from roundtrip import decode_rvz  # noqa: E402


PACKAGE = "com.romcomp.directreadprobe"
RUNNER = PACKAGE + "/com.romcomp.app.DirectReadProbe"


def run(args):
    adb = ["adb", "-s", args.serial]
    args.report.parent.mkdir(parents=True, exist_ok=True)

    def exported(name):
        return subprocess.check_output([*adb, "exec-out", "run-as", PACKAGE, "cat", "files/" + name])

    def compare_source(image, name):
        with subprocess.Popen([*adb, "exec-out", "run-as", PACKAGE, "cat", "files/" + name],
                              stdout=subprocess.PIPE) as process:
            view = memoryview(image)
            offset = 0
            while chunk := process.stdout.read(1024 * 1024):
                if chunk != view[offset:offset + len(chunk)]:
                    raise AssertionError(f"{name} differs from the decoded bytes at or after {offset}")
                offset += len(chunk)
            if process.wait() != 0 or offset != len(view):
                raise AssertionError(f"{name} did not supply the expected number of bytes")

    existing = subprocess.check_output([*adb, "shell", "pm", "list", "packages", PACKAGE], text=True)
    if f"package:{PACKAGE}" in existing.splitlines():
        raise RuntimeError("The probe is already installed. Save its results before running again.")
    subprocess.run([*adb, "install", args.apk], check=True)
    try:
        capture = subprocess.run([*adb, "shell", "am", "instrument", "-w", RUNNER],
                                 check=True, capture_output=True, text=True)
        transcript = capture.stdout + capture.stderr
        args.report.write_text(transcript, encoding="utf-8")
        print(transcript, end="", flush=True)
        if "INSTRUMENTATION_CODE: -1" not in transcript:
            raise AssertionError("The Android probe did not finish successfully")
        verified = []
        for name in ("patterned", "sparse"):
            hashes = set()
            for method in ("staged", "direct"):
                for trial in (1, 2):
                    filename = f"{name}-{method}-{trial}.rvz"
                    output = exported(filename)
                    sha = hashlib.sha256(output).hexdigest()
                    if not re.search(fr"{name} {method} {trial} .*sha256={sha}", transcript):
                        raise AssertionError(f"{filename} does not match the hash reported on the device")
                    hashes.add(sha)
                    if len(hashes) != 1:
                        raise AssertionError(f"The compressed files differ for {name}")
                    if method == "staged" and trial == 1:
                        compare_source(decode_rvz(output), name + ".iso")
            verified.append(f"{name}: four matching RVZ files; decoded bytes match the original ISO")
        for name in ("pipe", "slice"):
            compare_source(decode_rvz(exported(name + "-fallback.rvz")), "small.iso")
            verified.append(f"{name}: fallback RVZ decodes byte for byte")
        summary = "\n".join(verified) + "\n"
        print(summary, end="")
        with args.report.open("a", encoding="utf-8") as report:
            report.write("\nIndependent verification\n" + summary)
    finally:
        subprocess.run([*adb, "uninstall", PACKAGE], check=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--serial", required=True)
    parser.add_argument("--apk", required=True, type=Path)
    parser.add_argument("--report", required=True, type=Path)
    run(parser.parse_args())
