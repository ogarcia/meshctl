# meshctl's website

The website of meshctl, served at <https://meshctl.ogarcia.me> by GitHub Pages,
which `.github/workflows/pages.yml` makes and publishes on every change to it
in `master`.

Plain HTML and one stylesheet, `meshctl.css`, as Meshview's is. It is made of
meshctl's own pieces: its bars, buttons and cards, and the colours of both its
themes, light or dark as the browser is, in its amber; with the Inter typeface
(`fonts/`, SIL Open Font License) and Tabler's icons (`icons/`, MIT). The flag
in the foot is an SVG in `flags/`, as emoji flags do not show on Windows.

## Its pages, in every language

There are three: `index.html`, meshctl's own page; `guide.html`, which tells
how to use meshctl once it runs, with the interface's own words for what it
names, so that when the interface changes what the guide tells, the guide
changes with it; and `fakes.html`, the fake radios' page: what they are, how
to get and run them, their panel, command line, scenarios, files and API, in
short; `fakes/README.md` is their whole reference, and when they change what
the page tells, the page changes with them.

Each is a template in `pages/`, its texts `{{ key }}`s whose words are in
`locales/website/<code>.json`, one file to a language, as the interface's are
in the other catalogs in `locales/` (whose README says how they are kept up
with English). `meshctl-site`, in `site/`, puts each page together in each
language that has a file: English at the root, the others in a folder of their
code, `es/guide.html`. What a page says by its language rather than in words,
its address, the links to it in the others, the way to the stylesheet, is a
`{{ @name }}`, which `site/src/main.rs` lists.

- **Changing a page**: its markup in its template, its words in every
  language's file. A new text is a new key, in every file.
- **A new language**: copy `locales/website/en.json` to `<code>.json` and
  translate it, whole: its pages are made from then on. The language has to be
  one meshctl speaks already, in `locales/src/lib.rs`.

`cargo test -p meshctl-site` checks that the templates use every text and only
those there are, that every language has them all, and that a translation keeps
its text's markup, but for the words in it (an `alt`, an `aria-label`), and
puts no straight quote outside it, as some go in an attribute.

## Its pictures

The screenshots in `shots/` are WebP, from the panel in its dark theme: the
desktop ones 1600×900, the phone ones twice a 393-pixel-wide screen. The mesh
is the one around A Coruña that a radio there hears, its map light; the chat,
the link window and the repeater's page come from fake-meshcore, its channels
Galicia's, its contacts given in its file and its messages written for them,
in each language that has its own: `shots/<code>-*.webp`, English's where it
has none. Those of the fake radios, `fakes-*.webp`, are of their panel, in
English, so every language shows the same ones: the radios started from
`fakes/examples/`, with `past 0` and `chat 0` set up on the Meshtastic one and
`chat 1` on the MeshCore one. `og.png` is the picture a link to the site shows
where it is pasted, 1200×630.

## Looking at it before publishing

```sh
cargo run -p meshctl-site
cd target/site && python3 -m http.server 8000
```
