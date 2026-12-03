# meshctl's translations

Every text meshctl shows people is here, one JSON file per language in each
catalog, English being the reference:

| Catalog    | What it holds                                                   |
| ---------- | --------------------------------------------------------------- |
| `panel/`   | The interface: its menus, buttons, messages and notifications   |
| `codes/`   | The radios' codes and the settings, in words (see below)        |
| `system/`  | What the daemon and the desktop app say outside the interface   |
| `cli/`     | The command line, `meshctl`: its help and its messages          |
| `website/` | The website's pages, <https://meshctl.ogarcia.me>               |

Each file is a flat object of texts by key, the same keys in every language.
A text a language lacks shows in English meanwhile. `cargo test -p
meshctl-locales` checks that every language has every key English has, and
the same values in braces in each text: `{{ name }}` in the interface's,
`{name}` in the others'.

The website's are whole paragraphs, with their markup: a link, a word in bold.
A translation keeps the markup and puts its own words around it. A language
has the website in its own words only once its file is there and whole; until
then, its pages are not made. `website/README.md` says how they are made.

## Correcting a text

Change it in its language's file, and nowhere else. Keep the keys and the
values in braces as they are; their order, and the words around them, are
the language's own.

## Keeping up with English

Each catalog's `checked.json` keeps, for every translation, a print of the
English text it was checked against and one of itself. `cargo test -p
meshctl-locales` fails when they no longer match, and says which:

- **Behind English**: English changed, the translation did not. Say it again
  and record it, below; or, if it still holds as it is, record it by its key:
  `MESHCTL_LOCALES_CHECKED=key,key cargo test -p meshctl-locales`.
- **Changed since recorded**: a translation corrected, or new. Record it.

`MESHCTL_LOCALES_CHECKED=1 cargo test -p meshctl-locales` records every
translation changed since, as looked at when it was changed; one behind it
leaves behind. So, changing an English text, change its translations in the
same go and record them; a mere slip in English is told by its key.

`checked.json` is written by the test, never by hand.

## The codes

The radios name things by codes, which `codes/` puts in words, by kind:

- `section.<name>`: the configuration's sections and the modules
  (`section.mqtt`).
- `region.<CODE>`, `role.<CODE>`: the LoRa regions and the nodes' roles,
  shown with the code after (`Unión Europea 868 MHz (EU_868)`).
- `routing_error.<CODE>`, `store_forward.<CODE>`: why a packet was not
  delivered, and what a Store & Forward packet is.
- `field.<section>.<field>`, and `field.<section>.<field>.about`: a
  setting's label and its description, as the protobufs say them. English
  has none of these: it shows the protobufs' own words.
- `choice.<field>.<CODE>`: a setting's choices, by the last part of the
  field's name.
- `interval.*`: what an interval at zero, or at its most, means.

A code with no words shows as it is, the code itself.

## Adding a language

1. Add its variant to `Language` in `api/src/lib.rs`, as the preferences
   keep it, and its row to `languages!` in `locales/src/lib.rs`: its code,
   its name in its own words, its BCP 47 tag, how it writes decimals and
   thousands, and the language of Emojibase's emoji names nearest to it.
2. Copy each catalog's `en.json` to `<code>.json`, translate it, and record
   it: `MESHCTL_LOCALES_CHECKED=1 cargo test -p meshctl-locales`. The
   website's can come later: until it is there, the website is not made in
   the language.
3. The Android app and the Linux desktop entry keep their own few words
   where their platforms want them: `desktop/gen/android/app/src/main/res/
   values-<code>/strings.xml`, and `desktop/flatpak/`.

The interface, the daemon, the desktop app and the command line take the
new language from there.
