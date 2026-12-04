"""Writes the PDF fixtures of tests/pdf_import.rs. Run from this folder: python make_fixtures.py

The files are committed; this script records how they were made. Standard library only.
All drawing is in millimetres through a `cm` of 72/25.4.
"""
import base64
import zlib

MM = 72 / 25.4
K = 0.5522847498  # control distance of a quarter circle, as a share of its radius


def circle(cx, cy, r):
    k = K * r
    return (
        f"{cx + r} {cy} m "
        f"{cx + r} {cy + k} {cx + k} {cy + r} {cx} {cy + r} c "
        f"{cx - k} {cy + r} {cx - r} {cy + k} {cx - r} {cy} c "
        f"{cx - r} {cy - k} {cx - k} {cy - r} {cx} {cy - r} c "
        f"{cx + k} {cy - r} {cx + r} {cy - k} {cx + r} {cy} c h"
    )


def compressed():
    """PDF 1.5: page tree in an object stream, a cross-reference stream, Flate content,
    a form XObject, a clip path, an inline image, an open path and a path painted twice."""
    content = (
        f"q {MM:.6f} 0 0 {MM:.6f} 0 0 cm\n"
        "0 0 200 300 re W n\n"            # clip: not a drawing
        "10 10 100 50 re f\n"             # the rectangle, filled...
        "10 10 100 50 re S\n"             # ...and stroked: one piece
        f"{circle(150, 200, 30)} B\n"     # a circle, filled and stroked at once
        "20 250 m 80 250 l 50 290 l s\n"  # a triangle closed by `s`
        "120 20 m 180 20 l 180 60 l S\n"  # an open path
        "190 290 5 5 re f\n"              # too small to be a piece
        "/Fm1 Do\n"                       # a nested drawing: a 40 mm square
        "Q\n"
        "BI /W 1 /H 1 /CS /G /BPC 8 ID \xff EI\n"
    ).encode("latin-1")
    form = b"0 0 40 40 re S\n"
    packed = [
        (1, b"<< /Type /Catalog /Pages 2 0 R >>"),
        (2, f"<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 {200 * MM:.4f} {300 * MM:.4f}] >>".encode()),
        (3, b"<< /Type /Page /Parent 2 0 R /Contents 5 0 R /Resources << /XObject << /Fm1 6 0 R >> >> >>"),
    ]
    header, body = b"", b""
    for number, text in packed:
        header += f"{number} {len(body)} ".encode()
        body += text + b"\n"
    object_stream = zlib.compress(header + body)
    out = bytearray(b"%PDF-1.5\n%\xe2\xe3\xcf\xd3\n")
    offsets = {}

    def stream(number, dictionary, data):
        offsets[number] = len(out)
        out.extend(f"{number} 0 obj\n<< {dictionary} /Length {len(data)} >>\nstream\n".encode())
        out.extend(data)
        out.extend(b"\nendstream\nendobj\n")

    stream(4, f"/Type /ObjStm /N {len(packed)} /First {len(header)} /Filter /FlateDecode", object_stream)
    stream(5, "/Filter /FlateDecode", zlib.compress(content))
    stream(6, "/Type /XObject /Subtype /Form /BBox [0 0 40 40] /Matrix [1 0 0 1 20 100] /Filter /FlateDecode", zlib.compress(form))
    xref_at = len(out)
    rows = bytearray()
    rows += bytes([0]) + (0).to_bytes(4, "big") + bytes([255])        # 0: free
    for index, (number, _) in enumerate(packed):                         # 1-3: in object 4
        rows += bytes([2]) + (4).to_bytes(4, "big") + bytes([index])
    for number in (4, 5, 6):                                             # 4-6: at an offset
        rows += bytes([1]) + offsets[number].to_bytes(4, "big") + bytes([0])
    rows += bytes([1]) + xref_at.to_bytes(4, "big") + bytes([0])         # 7: this stream
    out.extend(
        f"7 0 obj\n<< /Type /XRef /Size 8 /W [1 4 1] /Root 1 0 R /Length {len(rows)} >>\nstream\n".encode()
    )
    out.extend(rows)
    out.extend(f"\nendstream\nendobj\nstartxref\n{xref_at}\n%%EOF\n".encode())
    return bytes(out)


def classic():
    """PDF 1.6: a classic table, two pages, ASCII85 over Flate, UserUnit 2, a rotated page,
    contents split over two streams, and the `v` and `y` curve operators."""
    def a85(data):
        return base64.a85encode(zlib.compress(data), adobe=True)[2:]  # without the leading <~

    first_a = b"q 1 0 0 1 36 36 cm\n0 0 72 144 re\n"   # one path over two streams
    first_b = b"S\nQ\n"
    # A lens: two arcs drawn with the shorthand operators.
    second = b"72 72 m 108 144 216 144 v 180 72 72 72 y h S\n"
    objects = [
        b"<< /Type /Catalog /Pages 2 0 R >>",
        b"<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>",
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 288 288] /UserUnit 2 /Contents [5 0 R 6 0 R] >>",
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 288 288] /Rotate 90 /Contents 7 0 R >>",
    ]
    streams = [first_a, first_b, second]
    out = bytearray(b"%PDF-1.6\n")
    offsets = []
    for index, text in enumerate(objects):
        offsets.append(len(out))
        out.extend(f"{index + 1} 0 obj\n".encode() + text + b"\nendobj\n")
    for index, data in enumerate(streams):
        offsets.append(len(out))
        encoded = a85(data)
        out.extend(
            f"{len(objects) + index + 1} 0 obj\n<< /Filter [/ASCII85Decode /FlateDecode] /Length {len(encoded)} >>\nstream\n".encode()
        )
        out.extend(encoded + b"\nendstream\nendobj\n")
    xref_at = len(out)
    out.extend(f"xref\n0 {len(offsets) + 1}\n0000000000 65535 f \n".encode())
    for offset in offsets:
        out.extend(f"{offset:010d} 00000 n \n".encode())
    out.extend(f"trailer\n<< /Size {len(offsets) + 1} /Root 1 0 R >>\nstartxref\n{xref_at}\n%%EOF\n".encode())
    return bytes(out)


def encrypted():
    """Only what makes a reader refuse: a trailer that names an encryption dictionary."""
    return (
        b"%PDF-1.4\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n"
        b"2 0 obj\n<< /Type /Pages /Kids [] /Count 0 >>\nendobj\n"
        b"3 0 obj\n<< /Filter /Standard /V 1 /R 2 >>\nendobj\n"
        b"trailer\n<< /Size 4 /Root 1 0 R /Encrypt 3 0 R >>\n%%EOF\n"
    )


for name, data in (("compressed.pdf", compressed()), ("classic.pdf", classic()), ("encrypted.pdf", encrypted())):
    with open(name, "wb") as file:
        file.write(data)
    print(name, len(data))
