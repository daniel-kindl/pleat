"""Writes the encoding fixtures of pleat-files (spec AC-008, plan 8a).

The bytes come from Python's codecs, not from encoding_rs, so a round trip
through pleat-files can fail. Run from this directory: python3 generate.py
Each text is long enough for the encoding detector to recognize it.
"""

TEXTS = {
    "windows-1252": "Café déjà vu, naïve façade. Größe, Übermaß, señor, œuvre, “quotes” — €5.\n" * 6,
    "shift_jis": "日本語のテキストです。これは文字コードの検出の試験に使います。カタカナとひらがな、漢字。\n" * 6,
    "gb18030": "这是用于测试字符编码检测的中文文本。简体中文，汉字和标点符号。\n" * 6,
    "euc-kr": "이것은 문자 인코딩 감지를 시험하기 위한 한국어 텍스트입니다. 한글과 문장 부호.\n" * 6,
    "utf-8": "UTF-8: 日本語, Ελληνικά, עברית, العربية, emoji 👩‍💻.\n" * 3,
}

CODECS = {
    "windows-1252": "cp1252",
    "shift_jis": "shift_jis",
    "gb18030": "gb18030",
    "euc-kr": "euc_kr",
}

ENDINGS = {"lf": "\n", "crlf": "\r\n", "cr": "\r"}


def with_endings(text, style):
    lines = text.split("\n")[:-1]
    if style == "mixed":
        seps = ["\n", "\r\n", "\r"]
        return "".join(line + seps[i % 3] for i, line in enumerate(lines))
    return "".join(line + ENDINGS[style] for line in lines)


def write(name, data):
    with open(name, "wb") as out:
        out.write(data)


for style in ["lf", "crlf", "cr", "mixed"]:
    for label, codec in CODECS.items():
        write(f"{label}-{style}.txt", with_endings(TEXTS[label], style).encode(codec))
    utf8 = with_endings(TEXTS["utf-8"], style)
    write(f"utf-8-{style}.txt", utf8.encode("utf-8"))
    write(f"utf-8-bom-{style}.txt", b"\xef\xbb\xbf" + utf8.encode("utf-8"))
    write(f"utf-16le-bom-{style}.txt", b"\xff\xfe" + utf8.encode("utf-16-le"))
    write(f"utf-16be-bom-{style}.txt", b"\xfe\xff" + utf8.encode("utf-16-be"))

# Invalid bytes: a lone UTF-16 surrogate after a BOM, and Shift_JIS with a
# lead byte followed by a byte that cannot trail it.
write("invalid-utf-16le.txt", b"\xff\xfe" + "ok ".encode("utf-16-le") + b"\x00\xd8" + "x\n".encode("utf-16-le"))
write("invalid-shift_jis.txt", "日本語".encode("shift_jis") + b"\x82\x0a" + "テキスト\n".encode("shift_jis"))
