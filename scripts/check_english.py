"""Check authored source and decoded CLI and report copy."""
import html
from html.parser import HTMLParser
import os
from pathlib import Path
import subprocess
import sys
import unicodedata

ROOT = Path(__file__).resolve().parents[1]


if not __debug__:
    raise SystemExit("This checker requires Python assertions enabled")


def english_script(text):
    for character in html.unescape(text):
        if character.isalpha():
            assert unicodedata.name(character, "").startswith("LATIN "), (
                "Non-Latin authored character", f"U+{ord(character):04X}"
            )


class ReportCopy(HTMLParser):
    def __init__(self):
        super().__init__(convert_charrefs=True)
        self.root_seen = False

    def handle_starttag(self, tag, attrs):
        attributes = dict(attrs)
        if tag == "html":
            assert attributes == {"lang": "en", "dir": "ltr"}
            self.root_seen = True
        assert tag not in {"script", "iframe", "object", "embed"}
        assert attributes.get("lang", "en") == "en"
        assert attributes.get("dir", "ltr") == "ltr"
        for key, value in attrs:
            assert not key.startswith("on")
            if key in {"alt", "title", "aria-label", "content", "placeholder"} and value:
                english_script(value)
            if key in {"href", "src"} and value:
                assert value.startswith("#")

    def handle_data(self, data):
        english_script(data)


for folder, suffixes in {
    "src": {".rs"}, "docs": {".md"}, "scripts": {".py"},
    "tests": {".rs"}, "examples": {".rs"}, "fixtures": {".json"}, "schemas": {".json"},
}.items():
    for path in (ROOT / folder).iterdir():
        if path.suffix in suffixes:
            english_script(path.read_text())
for file in ("Cargo.toml", "README.md", "STATUS.md", "CONTRIBUTING.md", "SECURITY.md"):
    english_script((ROOT / file).read_text())
binary, report, *locales = sys.argv[1:]
for locale in locales or ["C"]:
    env = dict(os.environ, LC_ALL=locale)
    help_text = subprocess.check_output([binary, "--help"], env=env, text=True)
    assert "AegisSec Gate" in help_text and "evidence verify" in help_text
    english_script(help_text)
    error = subprocess.run([binary, "invalid-command"], env=env, capture_output=True, text=True)
    assert error.returncode == 2 and "command failed" in error.stderr
    english_script(error.stderr)
parser = ReportCopy()
markup = Path(report).read_text()
parser.feed(markup)
assert parser.root_seen and "Unsigned evidence" in markup and "business effect" in markup
print("English copy checks passed")
