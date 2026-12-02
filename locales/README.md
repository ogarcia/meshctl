# meshctl's translations

Every text meshctl shows people is here, one JSON file per language in each
catalog, English being the reference:

| Catalog   | What it holds                                                    |
| --------- | ---------------------------------------------------------------- |
| `panel/`  | The interface: its menus, buttons, messages and notifications    |
| `codes/`  | The radios' codes and the settings, in words (see below)         |
| `system/` | What the daemon and the desktop app say outside the interface    |
| `cli/`    | The command line, `meshctl`: its help and its messages           |

Each file is a flat object of texts by key, the same keys in every language.
A text a language lacks shows in English meanwhile. `cargo test -p
meshctl-locales` checks that every language has every key English has, and
the same values in braces in each text: `{{ name }}` in the interface's,
`{name}` in the others'.

## Correcting a text

Change it in its language's file, and nowhere else. Keep the keys and the
values in braces as they are; their order, and the words around them, are
the language's own.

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
2. Copy each catalog's `en.json` to `<code>.json` and translate it.
3. The Android app and the Linux desktop entry keep their own few words
   where their platforms want them: `desktop/gen/android/app/src/main/res/
   values-<code>/strings.xml`, and `desktop/flatpak/`.

The interface, the daemon, the desktop app and the command line take the
new language from there.
