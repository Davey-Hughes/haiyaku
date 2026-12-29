//! Invented EPUBs for the collections tests, independent of extraction.

use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};

use zip::write::SimpleFileOptions;

const CONTAINER: &str = r#"<container xmlns="urn:oasis:names:tc:opendocument:xmlns:container" version="1.0">
  <rootfiles><rootfile full-path="content.opf" media-type="application/oebps-package+xml"/></rootfiles>
</container>"#;

/// Introduction at 0, Island at 1–4, intermission at 5, Port at 6–8, and notes at 9.
pub fn plays(dir: &Path) -> PathBuf {
    write_plays(dir, "plays.epub", Some(NCX), None, false)
}

pub fn plays_with_nav(dir: &Path) -> PathBuf {
    write_plays(dir, "plays-nav.epub", None, Some(NAV), false)
}

pub fn plays_with_unlinked_groups(dir: &Path) -> PathBuf {
    let nav = NAV.replace(
        r##"<li><a href="../plays.xhtml#island">Act I</a><ol>
        <li><a href="../plays.xhtml#first">Dawn</a></li>
        <li><a href="../%70lays.xhtml#%73econd">Dawn</a></li>
      </ol></li>"##,
        r##"<li><span><span>Act</span> I</span><ol>
        <li><a href="../plays.xhtml#first"><span>Dawn</span></a></li>
      </ol></li>
      <li><span>Act II</span><ol>
        <li><a href="../plays.xhtml#second">Dawn</a></li>
      </ol></li>"##,
    );
    write_plays(dir, "plays-unlinked-groups.epub", None, Some(&nav), false)
}

pub fn plays_with_unresolvable_ncx(dir: &Path, with_nav: bool) -> PathBuf {
    let ncx = r##"<ncx xmlns="http://www.daisy.org/z3986/2005/ncx/" version="2005-1"><navMap>
      <navPoint id="bad"><navLabel><text>Unresolvable</text></navLabel><content src="../plays.xhtml#absent"/></navPoint>
      <navPoint id="inline"><navLabel><text>Mid-text</text></navLabel><content src="../plays.xhtml#inline"/></navPoint>
    </navMap></ncx>"##;
    write_plays(dir, "plays-unresolvable-ncx.epub", Some(ncx), with_nav.then_some(NAV), true)
}

pub fn plays_with_broken_markers(dir: &Path) -> PathBuf {
    let ncx = NCX.replace(
        "</navMap>",
        r##"<navPoint id="bad-link"><navLabel><text>Missing scene</text></navLabel>
          <content src="../plays.xhtml#absent"/></navPoint></navMap>"##,
    );
    write_plays(dir, "plays-broken.epub", Some(&ncx), None, true)
}

pub fn plays_without_toc(dir: &Path) -> PathBuf {
    write_plays(dir, "plays-no-toc.epub", None, None, false)
}

pub fn outlined_book(dir: &Path, name: &str, entries: &str, body: &str) -> PathBuf {
    let nav = format!(
        r#"<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops">
        <body><nav epub:type="toc"><ol>{entries}</ol></nav></body></html>"#
    );
    let document = format!(r#"<html xmlns="http://www.w3.org/1999/xhtml"><body>{body}</body></html>"#);
    write_book(dir, name, None, Some(&nav), &document)
}

pub fn plays_with_both_tables(dir: &Path, usable_ncx: bool) -> PathBuf {
    let ncx =
        if usable_ncx { NCX.replace(">Island<", ">The Island<") } else { NCX.replace("../plays.xhtml", "other.xhtml") };
    write_plays(dir, "plays-both.epub", Some(&ncx), Some(NAV), false)
}

fn write_plays(dir: &Path, name: &str, ncx: Option<&str>, nav: Option<&str>, broken: bool) -> PathBuf {
    let (inline, duplicate, dangling) =
        if broken { (r#"<span id="inline"/>"#, r#" id="gap""#, r#"<a id="dangling"/>"#) } else { ("", "", "") };
    let document = format!(
        r#"<html xmlns="http://www.w3.org/1999/xhtml"><head><title>Two Plays</title></head><body>
          <h1 id="intro">Introduction</h1>
          <section id="island"><h2 id="first">Scene I: Dawn</h2>
          <p>A{inline}da Marsh lights a lamp.</p>
          <a name="second"></a><p id="empty">&#173;</p><h2 id="dawn#two">Scene II: Dawn</h2>
          <p>The tide cuts off the path.</p></section>
          <h2 id="gap">Intermission</h2>
          <section id="port"><h2{duplicate}>Port</h2>
          <p>Ada Quinn waits at the quay.</p>
          <p>The boat comes in at dusk.</p></section>
          <p id="notes">Notes on the plays.</p>
          {dangling}</body></html>"#
    );
    write_book(dir, name, ncx, nav, &document)
}

fn write_book(dir: &Path, name: &str, ncx: Option<&str>, nav: Option<&str>, document: &str) -> PathBuf {
    let ncx_item = ncx.map_or("", |_| r#"<item id="ncx" href="nav/toc.ncx" media-type="application/x-dtbncx+xml"/>"#);
    let nav_item = nav
        .map_or("", |_| r#"<item id="nav" href="nav/nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>"#);
    let spine_toc = ncx.map_or("", |_| r#" toc="ncx""#);
    let package = format!(
        r#"<package xmlns="http://www.idpf.org/2007/opf" xmlns:dc="http://purl.org/dc/elements/1.1/"
            version="3.0" unique-identifier="book-id">
          <metadata><dc:identifier id="book-id">urn:example:plays</dc:identifier>
            <dc:title>Two Plays</dc:title><dc:language>en</dc:language></metadata>
          <manifest><item id="plays" href="plays.xhtml" media-type="application/xhtml+xml"/>{ncx_item}{nav_item}</manifest>
          <spine{spine_toc}><itemref idref="plays"/></spine>
        </package>"#
    );
    let path = dir.join(name);
    let mut zip = zip::ZipWriter::new(File::create(&path).unwrap());
    let files = [
        ("mimetype", Some("application/epub+zip")),
        ("META-INF/container.xml", Some(CONTAINER)),
        ("content.opf", Some(package.as_str())),
        ("plays.xhtml", Some(document)),
        ("nav/toc.ncx", ncx),
        ("nav/nav.xhtml", nav),
    ];
    for (file, text) in files {
        if let Some(text) = text {
            zip.start_file(file, SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored))
                .unwrap();
            zip.write_all(text.as_bytes()).unwrap();
        }
    }
    zip.finish().unwrap();
    path
}

const NCX: &str = r##"<ncx xmlns="http://www.daisy.org/z3986/2005/ncx/" version="2005-1"><navMap>
  <navPoint id="intro"><navLabel><text>Introduction</text></navLabel><content src="../plays.xhtml#intro"/></navPoint>
  <navPoint id="island"><navLabel><text>Island</text></navLabel><content src="../plays.xhtml#island"/>
    <navPoint id="act"><navLabel><text>Act I</text></navLabel><content src="../plays.xhtml#island"/>
      <navPoint id="first"><navLabel><text>Dawn</text></navLabel><content src="../plays.xhtml#first"/></navPoint>
      <navPoint id="second"><navLabel><text>Dawn</text></navLabel><content src="../%70lays.xhtml#%73econd"/></navPoint>
    </navPoint>
  </navPoint>
  <navPoint id="gap"><navLabel><text>Intermission</text></navLabel><content src="../plays.xhtml#gap"/></navPoint>
  <navPoint id="port"><navLabel><text>Port</text></navLabel><content src="../plays.xhtml#port"/></navPoint>
  <navPoint id="notes"><navLabel><text>Notes</text></navLabel><content src="../plays.xhtml#notes"/></navPoint>
</navMap></ncx>"##;

const NAV: &str = r##"<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops">
  <head><title>Contents</title></head><body><nav epub:type="toc"><ol>
    <li><a href="../plays.xhtml#intro">Introduction</a></li>
    <li><a href="../plays.xhtml#island">Island</a><ol>
      <li><a href="../plays.xhtml#island">Act I</a><ol>
        <li><a href="../plays.xhtml#first">Dawn</a></li>
        <li><a href="../%70lays.xhtml#%73econd">Dawn</a></li>
      </ol></li>
    </ol></li>
    <li><a href="../plays.xhtml#gap">Intermission</a></li>
    <li><a href="../plays.xhtml#port">Port</a></li>
    <li><a href="../plays.xhtml#notes">Notes</a></li>
  </ol></nav></body></html>"##;
