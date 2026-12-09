# Writes the fixtures (committed, so run.sh does not need Python). The seeded "Notes" docs have no body, so these follow
# the AC-2.7 shape: Notes with an attached image and its child Meeting 1, plus heavy Vietnamese and a 20-doc export.
import json, pathlib, struct, unicodedata, zlib
here = pathlib.Path(__file__).parent

def png(w, h):
    rows = b"".join(b"\0" + b"".join(bytes((x * 255 // w, y * 255 // h, 128)) for x in range(w)) for y in range(h))
    chunk = lambda t, d: struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d))
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(rows)) + chunk(b"IEND", b"")

(here / "photo.png").write_bytes(png(320, 180))
IMG = "00000000-0000-4000-8000-0000000000aa"

lower = "".join(c + "".join(unicodedata.normalize("NFC", c + t) for t in "̣̀́̉̃") for c in "aăâeêioôơuưy") + "đ"
upper = lower.upper()
pangram = "Đường đi khó, không khó vì ngăn sông cách núi mà khó vì lòng người ngại núi e sông."
grid = "\n\n".join([
    "Thường: " + lower, "HOA: " + upper,
    "**Đậm: " + lower + "**", "**" + upper + "**",
    "*Nghiêng: " + lower + "*", "*" + upper + "*",
    "***Đậm nghiêng: " + lower + "***",
    "`mã: " + lower + "`", "`" + upper + "`",
])
body = f"""# Tiêu đề cấp một: Độ tin cậy

## Mục tiêu quý này

{pangram} **Chữ đậm có dấu** và *chữ nghiêng có dấu*, [liên kết](https://example.com/đường-dẫn).

Dạng tổ hợp (NFD): {unicodedata.normalize("NFD", pangram)}

- Gạch đầu dòng thứ nhất
- Gạch đầu dòng thứ hai
    - Mục lồng nhau: ưỡn ngực, khuỷu tay

3. Bước ba
4. Bước bốn

| Hạng mục | Người phụ trách | Hạn |
| --- | --- | --- |
| Sổ tay vận hành | Nguyễn Thị Ánh | Thứ Sáu |
| Sao lưu | Trần Đức Hưởng | Tuần sau |

> Trích dẫn: uống nước nhớ nguồn.

```
echo "Xin chào, thế giới"   # chú thích
```

---

Nhắc @[Lê Văn Quý](user:abc) về @[Câu chuyện số 12](story:12).

:::callout {{"tone":"info"}}
Ghi chú trong khung.
:::

Văn bản không được chạy: #read("/etc/passwd") $x^2$ <script>alert(1)</script> ![ảnh ngoài](http://example.invalid/a.png) [xấu](javascript:alert(1))
"""
notes = {"parts": [
    {"title": "Notes", "markdown": f"Ghi chú chung của dự án.\n\n{pangram}\n\n![ảnh đính kèm](attachment:{IMG})\n\n:::file {{\"attachmentId\":\"{IMG}\",\"name\":\"báo cáo.pdf\"}}\n:::\n"},
    {"title": "Meeting 1", "markdown": "## Cuộc họp\n\n1. Rà soát sổ tay\n2. Phân công\n"},
], "images": {IMG: "photo.png"}}
vietnamese = {"parts": [{"title": "Tiếng Việt: Đầy đủ dấu", "markdown": grid + "\n\n" + body + f"\n![ảnh](attachment:{IMG})\n"}], "images": {IMG: "photo.png"}}
long = "\n\n".join(f"## Phần {i}\n\n" + " ".join([pangram] * 8) for i in range(1, 7))
twenty = {"parts": [{"title": f"Tài liệu {n}", "markdown": long + f"\n\n![ảnh](attachment:{IMG})\n"} for n in range(1, 21)], "images": {IMG: "photo.png"}}
deep = "".join("  " * i + f"- mục sâu {i}\n" for i in range(40)) + "\n" + ">" * 40 + " trích dẫn sâu\n"
nested = {"parts": [{"title": "Lồng sâu", "markdown": deep}]}
for name, data in (("notes", notes), ("vietnamese", vietnamese), ("twenty", twenty), ("nested", nested)):
    (here / f"{name}.json").write_text(json.dumps(data, ensure_ascii=False, indent=1) + "\n")
