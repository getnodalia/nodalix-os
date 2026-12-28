# System typefaces

Arco 1.250 (Arch package 1.2.50) and Nodalia Emoji 1.0 use the same immutable Foundation revision. The installer retains Noto, CJK and Noto Color Emoji fallbacks. The session defaults select Arco for UI and documents and Arco Mono for fixed cells. Fontconfig prefers Nodalia Emoji for generic emoji, preserving explicit font requests. The release package replaces the previous Fluent Emoji dependency. Test upgrades from an existing image as well as a fresh install.

Test the package with tests/test_system_font.py and tests/test_nodalia_emoji.py. Verify the ISO size and boot both profiles before releasing. Pango versions with an older sequence classifier can split 60 mixed-tone sequences around U+1FAEF. A direct full-cluster shape produces one glyph. Do not remove the fallback or split a ZWJ cluster into individual characters.
