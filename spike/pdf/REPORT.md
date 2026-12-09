# Spike #177: PDF with Vietnamese

**Decision: Typst, used as a library inside the Rust app.** It keeps every Vietnamese character, uses a fraction of
Chromium's memory and is about 10 times faster. It needs the three guards listed under "What the port must do".

Run `./run.sh` (needs Docker only). Numbers are from a Linux container on an Apple Silicon Mac (Colima, 4 CPUs),
Typst 0.15.1, Chromium 156 (`chromium-headless-shell`), DejaVu 2.37 from Debian, 8 Dec 2026.

**Accepted by the user, 8 Dec 2026.** The export size and concurrency limits below belong to #200.

## R1: Vietnamese text (both pass)

The seeded "Notes" and "Meeting 1" docs have no body, so the fixtures were written for this spike
(`fixtures/make.py`): the AC-2.7 pair with an image and a file block, a document with every Vietnamese vowel and tone in
both cases and in regular, bold, italic, bold italic and mono, composed and decomposed text, and a 20-doc export.

- `pdftotext` finds every block of source text whole after NFC: 8/8, 32/32 and 260/260 for both engines.
- Fonts are embedded DejaVu subsets. Both pass the AC-2.7.7 checks (`%PDF-`, `XXXXXX+DejaVuSans`, an image), copied
  from the e2e test and run on the files, not through the app.
- Page 1 of the Vietnamese document was looked at for both: the marks are placed correctly. In DejaVu Sans Mono the
  acute of `ế` sits well to the right in both engines; that is the font.
- Text that looks like code (`#read("/etc/passwd")`, `<script>`) is printed as text.
- The `📎` roxpro puts before a file name has no glyph in DejaVu, including the 2.29 fonts roxpro ships, so it cannot
  appear in today's PDFs either. It is left out of the text check.

## R2: time and memory (whole container)

| Case | Typst: time / peak memory | Chromium: time / peak memory |
|---|---|---|
| first export, Notes | 7 ms / 14 MiB | 75 ms / 86 MiB |
| later exports, Vietnamese doc | 5 ms / 20 MiB | 50 ms / 91 MiB |
| 20 docs (40 pages) | 19 ms / 37 MiB | 156 ms / 155 MiB |
| 4 exports of 20 docs at once | 60 ms / 62 MiB | 271 ms / 296 MiB |
| 200 docs (400 pages), one run by hand | 0.2 s / 205 MiB | 1.7 s / 661 MiB |
| idle afterwards | 11 to 28 MiB | 54 to 85 MiB |

Chromium also adds about 300 MB of installed packages. Times for "first export" start inside the process and leave out
container start. Memory is the cgroup peak.

## R3: why Typst

The P5 target is a 128 MB app. Chromium alone passes that on one 20-doc export. Typst used 62 MiB with four such
exports at once (the app's own memory comes on top). Chromium also had to run with its sandbox off in the container.

## What the port must do

1. **Limit nesting.** Typst fails the whole export at about 40 nested lists or quotes ("maximum layout depth
   exceeded"). The spike draws levels past 12 flat, and all text survives. Chromium does not fail, but loses text pushed
   off the page.
2. **Check images first.** A file that does not decode fails the whole export in Typst (Chromium carries on). The port
   should test each image and fall back to its alt text. The spike treats every image as PNG; the port must name the
   format from the MIME type.
3. **Limit export size and how many run at once.** Memory grows about 0.5 MiB a page, so a large tree passes 128 MB.
   A compile cannot be cancelled once started. A compile error must become an API error, not a panic as here.

Also keep: user text goes into Typst only as string literals, and the Typst world serves nothing but that export's own
images (no file system, packages or network).

## Differences from today's PDFs

The comparison here is Typst against Chromium, not against roxpro's OpenHTMLtoPDF output, which was not produced.
Layout will not be identical. Seen in Typst: table headers are not bold, links are not underlined, tables are as wide as
their content rather than the page, and one very long unbroken string runs past the right margin. The first three are
style rules to add.

## Not tested

JPEG, GIF and WebP images, emoji and CJK text (DejaVu has no glyphs for most; Typst is set to no fallback), right-to-left
text, very wide tables, PDF accessibility, and memory under a real container limit.
