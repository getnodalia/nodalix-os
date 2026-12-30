# System typefaces

Arco and Arco Técnica 1.250, Arco Mono 1.310 (Arch package 1.5.0) and Nodalia Emoji 1.0 use the same immutable Foundation revision. Korean, Arabic (with Persian and Kurdish) and Armenian have fonts of their own beside them, `Nodalia Arco KR`, `Arabic` and `Armenian`, each with its Mono: Fontconfig places the right one just after Arco for text in that language, so no program has to ask for it. Chinese and Japanese stay on Noto Sans CJK. The installer retains Noto, CJK and Noto Color Emoji fallbacks. The session defaults select Arco for UI and documents and Arco Mono for fixed cells. Fontconfig prefers Nodalia Emoji for generic emoji, preserving explicit font requests. The release package replaces the previous Fluent Emoji dependency. Test upgrades from an existing image as well as a fresh install.

Test the package with tests/test_system_font.py and tests/test_nodalia_emoji.py. Verify the ISO size and boot both profiles before releasing. Pango versions with an older sequence classifier can split 60 mixed-tone sequences around U+1FAEF. A direct full-cluster shape produces one glyph. Do not remove the fallback or split a ZWJ cluster into individual characters.

## Supplemental scripts

The installer and release metapackage also carry nodalix-fonts-world. It is included once, as an installed-system package, to avoid duplicating its payload in the live root. Verify the final ISO size against the release asset limit. Its weak Fontconfig fallback runs after regional CJK, language preferences and the ordinary UI fonts. Unifont is deliberately last. Generic sans-serif and monospace point to Arco and Arco Mono. Earlier user choices take precedence.

The supplemental fonts retain their own names. Keep the OFL notices and credit files with them. The three locally staged regular Noto Sans files for Bamum, Cuneiform and Anatolian Hieroglyphs are unmodified from Debian fonts-noto-core. The two Unifont files use the OFL option. The upstream Plangothic, Noto Serif Tangut and UniHieroglyphica files are identified by the URLs and SHA-256 pins in the recipe.

For a coverage audit run `python3 tools/check-font-coverage.py /path/to/installed/fonts` with freetype-py, fonttools and unicodedata2 version 17.0.0. The test asks whether at least one of the files can rasterize each assigned Unicode 17 letter with a specific script. It does not imply full shaping, regional CJK preferences, combining marks, punctuation, or native Arco outlines for every letter.
