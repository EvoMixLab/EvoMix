"""Writes 20 PNG files of about 1.5 MB each, for client/.speed/pictures.test.tsx.

  python3 client/.speed/make-screenshots.py /tmp/evomix-speed

The pixels are random, so compression cannot make a file smaller than the 1.5 MB of its picture.
"""

import os
import struct
import sys
import zlib

COUNT = 20
WIDTH = 1000
# 1000 x 500 pixels of three bytes each are 1.5 MB before the filter bytes of the rows.
HEIGHT = 500


def chunk(kind: bytes, data: bytes) -> bytes:
    body = kind + data
    return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body) & 0xFFFFFFFF)


def picture() -> bytes:
    rows = b"".join(b"\x00" + os.urandom(WIDTH * 3) for _ in range(HEIGHT))
    header = struct.pack(">IIBBBBB", WIDTH, HEIGHT, 8, 2, 0, 0, 0)
    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", header)
        + chunk(b"IDAT", zlib.compress(rows, 1))
        + chunk(b"IEND", b"")
    )


def main() -> None:
    folder = sys.argv[1]
    os.makedirs(folder, exist_ok=True)
    for number in range(1, COUNT + 1):
        with open(os.path.join(folder, f"screenshot-{number}.png"), "wb") as file:
            file.write(picture())


if __name__ == "__main__":
    main()
