# SPDX-License-Identifier: GPL-3.0-or-later
"""Rebuild the blank Office and PDF documents embedded by the panel.

Only development needs Python. The installed widget copies a fixed template.
Run from this directory. The transparent canvas can be regenerated with
ffmpeg -f lavfi -i 'color=white@0:s=1920x1080,format=rgba' -frames:v 1 blank.png
"""
from pathlib import Path
from zlib import compress
from zipfile import ZIP_DEFLATED, ZipFile, ZipInfo

BASE = "http://schemas.openxmlformats.org"
OFFICE = f"{BASE}/officeDocument/2006/relationships"
PACKAGE = f"{BASE}/package/2006"
MIME = "application/vnd.openxmlformats-officedocument."


def rels(*links):
    entries = "".join(
        f'<Relationship Id="rId{i}" Type="{OFFICE}/{kind}" Target="{target}"/>'
        for i, (kind, target) in enumerate(links, 1)
    )
    return f'<Relationships xmlns="{PACKAGE}/relationships">{entries}</Relationships>'


def write(extension, parts, links):
    first = next(iter(parts))
    entries = "".join(
        f'<Override PartName="/{name}" ContentType="{MIME}{kind}+xml"/>'
        for name, (kind, _) in parts.items()
    )
    manifest = (
        f'<Types xmlns="{PACKAGE}/content-types">'
        '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>'
        f'<Default Extension="xml" ContentType="application/xml"/>{entries}</Types>'
    )
    files = {"[Content_Types].xml": manifest, "_rels/.rels": rels(("officeDocument", first))}
    files.update({name: xml for name, (_, xml) in parts.items()})
    files.update(links)
    with ZipFile(f"blank.{extension}", "w") as archive:
        for name, xml in files.items():
            entry = ZipInfo(name)
            entry.create_system = 3
            archive.writestr(entry, xml.encode(), compress_type=ZIP_DEFLATED)


def documents():
    word = f"{BASE}/wordprocessingml/2006/main"
    write("docx", {"word/document.xml": (
        "wordprocessingml.document.main",
        f'<w:document xmlns:w="{word}"><w:body><w:p/><w:sectPr>'
        '<w:pgSz w:w="11906" w:h="16838"/></w:sectPr></w:body></w:document>')}, {})
    sheet = f"{BASE}/spreadsheetml/2006/main"
    write("xlsx", {
        "xl/workbook.xml": ("spreadsheetml.sheet.main",
                            f'<workbook xmlns="{sheet}" xmlns:r="{OFFICE}"><sheets>'
                            '<sheet name="Hoja 1" sheetId="1" r:id="rId1"/></sheets></workbook>'),
        "xl/worksheets/sheet1.xml": ("spreadsheetml.worksheet",
                                     f'<worksheet xmlns="{sheet}"><sheetData/></worksheet>'),
    }, {"xl/_rels/workbook.xml.rels": rels(("worksheet", "worksheets/sheet1.xml"))})


def theme():
    palette = dict(dk1="101820", lt1="FFFFFF", dk2="233851", lt2="E8F0F9",
                   accent1="005B9E", accent2="008A85", accent3="D78319",
                   accent4="8054AB", accent5="BE4C78", accent6="528F39",
                   hlink="164EBE", folHlink="733692")
    colors = "".join(f'<a:{k}><a:srgbClr val="{v}"/></a:{k}>' for k, v in palette.items())
    fonts = "".join(f'<a:{kind}Font><a:latin typeface="Arco"/><a:ea typeface=""/>'
                    f'<a:cs typeface=""/></a:{kind}Font>' for kind in ("major", "minor"))
    fill = '<a:solidFill><a:schemeClr val="phClr"/></a:solidFill>'
    lines = "".join(f'<a:ln w="{w}">{fill}<a:prstDash val="solid"/></a:ln>' for w in (6350, 12700, 19050))
    style = '<a:effectStyle><a:effectLst/></a:effectStyle>'
    return (
        f'<a:theme xmlns:a="{BASE}/drawingml/2006/main" name="Nodalix"><a:themeElements>'
        f'<a:clrScheme name="Nodalix">{colors}</a:clrScheme><a:fontScheme name="Arco">{fonts}</a:fontScheme>'
        f'<a:fmtScheme name="Nodalix"><a:fillStyleLst>{fill*3}</a:fillStyleLst><a:lnStyleLst>{lines}</a:lnStyleLst>'
        f'<a:effectStyleLst>{style*3}</a:effectStyleLst><a:bgFillStyleLst>{fill*3}</a:bgFillStyleLst>'
        '</a:fmtScheme></a:themeElements></a:theme>'
    )


def presentation():
    ns = (f'xmlns:p="{BASE}/presentationml/2006/main" xmlns:r="{OFFICE}" '
          f'xmlns:a="{BASE}/drawingml/2006/main"')
    empty = ('<p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/>'
             '<p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/></p:spTree></p:cSld>')
    write("pptx", {
        "ppt/presentation.xml": ("presentationml.presentation.main",
            f'<p:presentation {ns}><p:sldMasterIdLst><p:sldMasterId id="2147483648" r:id="rId1"/>'
            '</p:sldMasterIdLst><p:sldIdLst><p:sldId id="256" r:id="rId2"/></p:sldIdLst>'
            '<p:sldSz cx="12192000" cy="6858000"/><p:notesSz cx="6858000" cy="9144000"/></p:presentation>'),
        "ppt/theme/theme1.xml": ("theme", theme()),
        "ppt/slides/slide1.xml": ("presentationml.slide", f'<p:sld {ns}>{empty}</p:sld>'),
        "ppt/slideLayouts/slideLayout1.xml": ("presentationml.slideLayout",
            f'<p:sldLayout {ns} type="blank" preserve="1">{empty}</p:sldLayout>'),
        "ppt/slideMasters/slideMaster1.xml": ("presentationml.slideMaster",
            f'<p:sldMaster {ns}>{empty}<p:clrMap bg1="lt1" tx1="dk1" bg2="lt2" tx2="dk2" '
            'accent1="accent1" accent2="accent2" accent3="accent3" accent4="accent4" '
            'accent5="accent5" accent6="accent6" hlink="hlink" folHlink="folHlink"/>'
            '<p:sldLayoutIdLst><p:sldLayoutId id="2147483649" r:id="rId1"/></p:sldLayoutIdLst></p:sldMaster>'),
    }, {
        "ppt/_rels/presentation.xml.rels": rels(("slideMaster", "slideMasters/slideMaster1.xml"),
                                               ("slide", "slides/slide1.xml")),
        "ppt/slides/_rels/slide1.xml.rels": rels(("slideLayout", "../slideLayouts/slideLayout1.xml")),
        "ppt/slideLayouts/_rels/slideLayout1.xml.rels": rels(("slideMaster", "../slideMasters/slideMaster1.xml")),
        "ppt/slideMasters/_rels/slideMaster1.xml.rels": rels(("slideLayout", "../slideLayouts/slideLayout1.xml"),
                                                          ("theme", "../theme/theme1.xml")),
    })


def pdf():
    data = b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n"
    xref = "xref\n0 5\n0000000000 65535 f \n"
    page = compress(b"q\nQ\n")
    objects = [
        b"<< /Type /Catalog /Pages 2 0 R >>",
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Resources << >> /Contents 4 0 R >>",
        f"<< /Length {len(page)} /Filter /FlateDecode >>\nstream\n".encode() + page + b"\nendstream",
    ]
    for i, body in enumerate(objects, 1):
        xref += f"{len(data):010d} 00000 n \n"
        data += f"{i} 0 obj\n".encode() + body + b"\nendobj\n"
    tail = f"trailer\n<< /Size 5 /Root 1 0 R >>\nstartxref\n{len(data)}\n%%EOF\n"
    Path("blank.pdf").write_bytes(data + (xref + tail).encode("ascii"))


if __name__ == "__main__":
    documents()
    presentation()
    pdf()
