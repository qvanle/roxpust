#!/usr/bin/env bash
# Needs Docker only. Builds the image, renders every fixture with both engines, one fresh container per measurement.
# R1: pdftotext finds every block of source text whole (NFC). R2: time and memory. PDFs are left in out/.
cd "$(dirname "$0")"
set -u
IMAGE=roxpust-spike-pdf
docker build -q -t $IMAGE . >/dev/null || exit 1
mkdir -p out
# (poppler in bookworm prints a harmless "Suspects object is wrong type" about Typst's tagged PDFs; it is hidden.)
run() { docker run --rm --network none ${MEM:+--memory $MEM --memory-swap $MEM} -v "$PWD/fixtures:/work/fixtures:ro" -v "$PWD/out:/work/out" $IMAGE "$@" 2> >(grep -v "Suspects object" >&2); }
for engine in typst chrome; do
  fail=0
  for fx in notes vietnamese twenty; do
    echo "== $engine / $fx"
    pdf=out/$engine-$fx.pdf
    run pdf-spike render $engine fixtures/$fx.json $pdf 20 1 || { echo "  render failed"; fail=1; continue; }
    run pdftotext -raw -enc UTF-8 $pdf out/$engine-$fx.txt
    run pdf-spike verify fixtures/$fx.json out/$engine-$fx.txt || fail=1
    run pdffonts $pdf | tail -n +3 | awk '{print $1, "embedded=" $(NF-4), "subset=" $(NF-3)}' | sed 's/^/  font: /'
    echo "  images: $(run pdfimages -list $pdf | tail -n +3 | grep -c ' image ') pages: $(run pdfinfo $pdf | awk '/^Pages/{print $2}')"
  done
  [ $fail = 0 ] && echo "R1 $engine: PASS" || echo "R1 $engine: FAIL"
  echo "== $engine / nested 40 deep (stress, not part of R1)"
  run pdf-spike render $engine fixtures/nested.json out/$engine-nested.pdf 0 1 && run pdftotext -raw -enc UTF-8 out/$engine-nested.pdf out/$engine-nested.txt && run pdf-spike verify fixtures/nested.json out/$engine-nested.txt
  echo "== $engine / vietnamese, 4 exports at once"
  run pdf-spike render $engine fixtures/vietnamese.json out/$engine-parallel.pdf 10 4
  echo "== $engine / twenty, 4 exports at once"
  run pdf-spike render $engine fixtures/twenty.json out/$engine-parallel20.pdf 5 4
done
