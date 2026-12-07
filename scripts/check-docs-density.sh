#!/usr/bin/env bash
# Check the measurable density rules of .rules/docs-style.md for docs/specs:
#
# - Rule 19: no prose paragraph over 3 sentences. Prose lines are lines outside headings,
#   tables, bullets, numbered lists, blockquotes, code blocks, `TBD:` lines, and the
#   `Status:`/`Owns:` header lines. A paragraph is a run of consecutive prose lines.
# - Rule 20: a numbered spec rule (e.g. `- CX-12. …`, `- SP-105. …`, `1. …` rule lines)
#   is a single sentence.
#
# Sentences are counted as `.`, `!` or `?` followed by whitespace or end of text.
# Abbreviations with a trailing dot inside backticks or links do not count.
#
#   scripts/check-docs-density.sh [FILE ...]
#
# Without arguments, checks all of docs/specs. Exits 1 and lists every violation when any
# paragraph or rule line breaks the limits. Needs bash, python3.
set -euo pipefail

cd "$(dirname "$0")/.."

python3 - "$@" <<'EOF'
import os, re, sys

args = sys.argv[1:]
files = []
if args:
    files = args
else:
    for root, _, fs in os.walk('docs/specs'):
        for fn in sorted(fs):
            if fn.endswith('.md'):
                files.append(os.path.join(root, fn))
files.sort()

def sentences(text):
    # strip inline code and links so their dots do not count
    text = re.sub(r'`[^`]*`', '', text)
    text = re.sub(r'\[[^\]]*\]\([^)]*\)', '', text)
    return len(re.findall(r'[.!?](?:\s|$)', text))

violations = []
for p in files:
    inblock = False
    para = []
    start = 0

    def flush(last):
        if not para:
            return
        n = sentences(' '.join(para))
        if n > 3:
            violations.append(
                f"{p}:{start}: paragraph of {n} sentences (max 3, rule 19): "
                f"{' '.join(para)[:70]}…")
        para.clear()

    for i, line in enumerate(open(p), 1):
        s = line.strip()
        if s.startswith('```'):
            inblock = not inblock
            flush(i)
            continue
        if inblock:
            continue
        is_structural = (
            not s
            or s.startswith(('#', '|', '>', 'TBD', 'Owns:', 'Status:'))
            or re.match(r'^[-*] ', s)
            or re.match(r'^\d+\. ', s)
        )
        if is_structural:
            flush(i)
            # rule 20: numbered rule lines are a single sentence
            m = re.match(r'^[-*] ([A-Z]{2,3}-\d+)[.:] (.*)', s)
            if m and sentences(m.group(2)) > 1:
                violations.append(
                    f"{p}:{i}: rule {m.group(1)} has more than one sentence (rule 20)")
            continue
        if not para:
            start = i
        para.append(s)
    flush(i if files else 0)

if violations:
    print("docs density violations:")
    for v in violations:
        print(f"  {v}")
    print(f"\n{len(violations)} violation(s). See .rules/docs-style.md rules 19 and 20.")
    sys.exit(1)
print(f"docs density OK: {len(files)} file(s) checked")
EOF
