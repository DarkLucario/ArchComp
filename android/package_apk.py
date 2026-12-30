"""Add the compiled Java and Rust code to the Android resource package."""

from pathlib import Path
from shutil import copyfile, copyfileobj
from sys import argv
from zipfile import ZipFile, ZipInfo


def add_file(package, source, name):
    entry = ZipInfo(name)
    entry.create_system = 3
    entry.external_attr = 0o100644 << 16
    with source.open("rb") as content, package.open(entry, "w") as destination:
        copyfileobj(content, destination)


def main():
    base, dex, library, output = map(Path, argv[1:])
    copyfile(base, output)
    with ZipFile(output, "a") as package:
        add_file(package, dex, "classes.dex")
        add_file(package, library, "lib/arm64-v8a/librom_compressor.so")


if __name__ == "__main__":
    main()
