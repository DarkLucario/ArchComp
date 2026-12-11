"""Add the compiled Java and Rust code to the Android resource package."""

from pathlib import Path
from shutil import copyfile
from sys import argv
from zipfile import ZIP_STORED, ZipFile


def main():
    base, dex, library, output = map(Path, argv[1:])
    copyfile(base, output)
    with ZipFile(output, "a", compression=ZIP_STORED) as package:
        package.write(dex, "classes.dex")
        package.write(library, "lib/arm64-v8a/librom_compressor.so")


if __name__ == "__main__":
    main()
