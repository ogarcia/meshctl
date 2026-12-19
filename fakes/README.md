# meshctl-fakes

Pretend radios, to work on meshctl without one, or without risking one: a
Meshtastic radio and a MeshCore companion radio, each reached over TCP as a
real one on the network is. They transmit nothing, anywhere. They live
here, beside what they test, and carry meshctl's version; each release
brings them as static binaries for Linux and macOS, an archive of their own,
`meshctl-fakes-*.tar.gz`, with the examples and this file. The website has
[a page on them](https://meshctl.ogarcia.me/fakes.html).

Each plays the firmware as meshctl's code reads it, from the firmware's own
source: they find out what meshctl gets wrong about its own reading, not
what that reading gets wrong about the radios. Real radios still have the
last word.

## Running them

From a release's archive, `./fake-meshtastic` and `./fake-meshcore`, as
below without `cargo run … --`; from the source:

```sh
cargo run -p meshctl-fakes --bin fake-meshtastic -- [--config <file>] [--ready-file <file>] [--stable] [--clock <offset>] [port] [api port]
cargo run -p meshctl-fakes --bin fake-meshcore -- [--config <file>] [--ready-file <file>] [--stable] [--clock <offset>] [port] [api port]
```

The port is the one clients reach the radio on, on every address: 4403 for
the Meshtastic radio and 5000 for the MeshCore one, as real ones, if neither
it nor the node's file gives one. Add it to meshctl as any radio on the
network, by its address and that port.

Port 0 is any free one, and its API's too, unless it is given one: as a
test starts a radio of its own, one for each, side by side. With
`--ready-file`, once it listens it writes there, whole, the ports it got,
`{"port": 43587, "api": 38193}` (`api` null without one): what a test
waits for, to know it is ready and where.

Each time it starts it is another radio, a name and number (a key, on
MeshCore) picked at random, as a radio fresh from the factory would be.
With `--stable`, or `MESHCTL_FAKE_STABLE=1` in its environment, it is the
same one every time on the same port, and another on the next: what a test
that restarts it, or a client that reconnects, counts on, with no file. A
node's file that says who it is wins over both.

With `--clock`, its clock starts so far off the host's: `--clock -2h`
behind, `--clock +3d` ahead, in seconds or so long (`s`, `m`, `h`, `d`);
`--clock unset`, a board with no clock of its own, which knows the time
only once a client tells it, and forgets it as it reboots. Without it, the
Meshtastic radio's is right and the MeshCore one's an hour behind. As it
runs, its `clock` state changes it alike (`radio clock=-2h`, or `PATCH
/radio`), and `/radio` says its time by it, `time`, and how far off it is
now, `clock_offset`, both none when it knows no time.

With `--config`, the radio starts set up as its node's file says (see
[A node's file](#a-nodes-file)). The ports given when it starts win over
the file's.

It also answers its API (see [Its API](#its-api)) on the port after its
own, 4404 and 5001, unless it is given another, when started or in its
file's `api` (0, none): on this machine only unless its file's `listen`
says otherwise. What another app or the mesh would do to it, the node it
is, and how it is now. Its reference is at `/docs`:

```sh
curl -X POST http://127.0.0.1:4404/command \
  -H 'Content-Type: application/json' -d '{"line": "run chat 0"}'
```

The same binary is a command line for a radio running: `do` and a command,
as the panel's command line takes it, said to its API on this machine (or
the one `--api host:port` gives), what it did printed; with no command,
each line read in, as a script, `#` for what is not said. It ends with 1 if
any went wrong.

```sh
fake-meshtastic do run chat 1
fake-meshtastic do node 'Ana*' answers=always
printf 'crowd 50\nrun dms\n' | fake-meshtastic do
```

## Its API

Both radios answer the same API; `/docs` has its reference, built from the
same calls, and `/openapi.json` the document behind it. At `/`, a panel
uses it by hand, by mouse or keys, as a terminal would: a command line
that takes what `/command` does (below), Tab completing it as
`/command/complete` says, the arrows going through the ways it shows and
Enter doing the one gone to, `help` a dialog with every command, scenario
and key; its sections on keys 1 to 5, folded to their keys or not as one
leaves them; the system's theme, or light or dark as picked; and what it
says as it goes in a drawer beside, on its key (`` ` ``). In them: what
can be done, the scenarios as forms, those set up to undo, the radio's own
commands as forms, and every other command with lines to give the command
line; the nodes it sees, to make, change (a form by tabs, a map for where)
or forget, many at once, picked as in a file manager (a tap each on a
phone); its conversations, as lines of a log, days apart, a line opened
for all known of it, to write in as its nodes, reply and react (Ctrl+K
finds one, Alt and the arrows go to the next); how the radio is, who it is
and where, on a map, to change; and, under *node*, the node it is: a form
for each section of its settings (a map for its place), its channels (and,
on Meshtastic, their link), and its file as JSON for what the forms do not
hold. The map is meshctl's Leaflet, its tiles OpenStreetMap's.

- **`/scenarios`** lists what the radio can have set up, by name, each
  scenario with what it takes, by name, in order, what it sets up, whether
  it can be undone and whether it is one of the user's own (`own`); `POST /scenarios/{name}` sets one up, given what it takes as a
  JSON object, and says what it did. A scenario brings what it needs, nodes
  of its own among it, and counts on nothing the radio has; what it brings
  is marked as its run's. `/scenarios/runs` has those set up that can be
  undone, and `DELETE /scenarios/runs/{id}` undoes one, taking away what it
  brought as far as it is still there. The tables below have them, and
  apart the radio's own commands, done at once, with no undo, through
  `/command`.
- **`/command`** does a line, as the panel's command line writes it: `run`
  and a scenario and what it takes, in order (`run chat 1`), one of the
  radio's own commands (`crowd 60`, in the tables below), or a command:
  `say #1 as HOP1 hello` (a node says something; a conversation is
  `#slot`, `#channel` or `@node`; on a MeshCore channel, `as` takes any
  name; on Meshtastic, `as me` has it typed on the radio itself (sent from
  it, its clients given a copy, as the firmware does), and `as !1234abcd`
  or `@!1234abcd`, a node it does not know, heard for the first time a hop
  away with no name; `at=-3d` before what is said, heard so long ago; on MeshCore,
  `via=REP1,REP2`, the repeaters it is heard passing through, `via=` none,
  straight from its sender, the message saying so as its packet does), `reply #1 as HOP1 I read you` and `react #1 👍 as HOP1` (to the
  last message there); `node` for
  the nodes it sees: `node Ana* answers=always` (only the fields given, as
  `PATCH /nodes/{id}`; `route=OSCR,?,HERC` by their names, `?` a hop not
  known, and `route_back` alike), `node add
  long_name=Ana short_name=ANA`, `node forget origin:crowd`, `node list
  role:ROUTER`; `radio` for the node it is: `radio name "New node" NN`,
  `radio pos 43.36 -8.41 [alt]`, `radio battery=55` (how it goes, as
  `/radio/schema` says; `null`, left to wander) or `radio
  config.lora.hopLimit=5` (any of its file, by its path), the two mixed if
  wished; `clear #1`, `undo [run]`, `reset` (empty again, as it starts, but
  for its own settings and channels: every scenario undone, every node and
  conversation forgotten, how it goes as by default, its clients dropped
  to read it anew), `reboot [seconds]` (every client's link drops, its
  port closes, refusing them, and it is back after so many seconds, its
  own if none, 8 on Meshtastic and 5 on MeshCore, its uptime from then),
  `power off` and `power on` (down until on again), and `help`. Nodes are picked by id, short name or name, a glob (`Ana*`), a
  `field:value` or `*`; a value is JSON if it reads as such, the word if
  not; what has spaces goes in quotes. Out of single quotes a backslash
  writes what can't be typed: `\a`, the bell Meshtastic alerts with at
  the end of a text (`say #0 as Ana ding\a`), `\n`, `\t`, `\xHH`,
  `\u{HHHH}`, or the character after it (`\\`, `\"`, `\ `); any other
  backslash is kept. It answers what it did, or why
  not. `GET /commands` says every command, with what it takes or lines
  that use it, and the scenarios, for help. `GET /command/complete?line=…`
  says how a line may go on: each way
  as the line would read, ready for what follows, as shown and what it
  does.
- **`/events`** is everything the radio says it did or saw done to it, as
  printed on its output, each numbered (`n`, from 1), of a `kind` and with
  what that kind has besides: `ready` (its ports); clients `connected` and
  `closed` (`reason`: `gone`, `taken_over` by a newer one, or
  `radio_down` as it reboots or powers off); `power` (`power`:
  `rebooting`, back after `seconds`, `off` or `on`); what they
  sent, all of it, `received`, and of a packet whether it was `accepted`
  or `refused` (`reason`: `rate_limit`, `duty_cycle`, `queue_full`,
  `duplicate`, `traceroute_broadcast`, `no_channel`), `of` the `received` it was;
  `config_asked` (its `nonce`; on a MeshCore radio, DEVICE_QUERY and
  APP_START); what it `answered` them (a QueueStatus, a notification, its
  own routing error) and what it passes on to them, `heard`;
  `queue_freed`; `state_changed`, through the API, a command or a
  scenario, and how; what it published to its MQTT broker, its uplink
  on, `uplinked` (`topic`, `packet_id`, `port`, the envelope's `raw`);
  and the rest, for people, `note`. Each says `client`,
  the connection it is about, from 1, and `t_ms`, milliseconds since the
  radio started, steadily, to tell how long between two. What went over
  the wire is its `message`, as the radio's format reads it, protobuf's
  JSON on a Meshtastic radio (its own `bytes` in base64), a frame's `code`
  by the firmware's name on a MeshCore one, and its `raw` bytes in hex; a
  Meshtastic packet's `payload`, read as its port has it, besides. The
  last 5000 are kept while it runs.

  A browser, or anyone asking for `text/event-stream`, follows them as
  server-sent events, each with its number as its id: those kept first,
  all of them, or those after `after` or the one `Last-Event-ID` gives, as
  a browser asks when it follows again; a panel loaded again misses
  nothing, and one too far behind is told, with a `lagged` event. Asked
  for otherwise, they come as a JSON array, of those after `after`, of the
  kinds in `kind` (separated by commas), at once, or, with `wait`, as soon
  as there is one, up to so many seconds: for a test, keeping the number
  of the last it had, to ask again from. After one no longer kept, it
  answers 410, rather than leave some out unsaid:

  ```sh
  curl 'http://127.0.0.1:4404/events?after=12&kind=accepted,refused&wait=5'
  ```
- **`/node`** is the node it is, in its file's shape, as JSON: its secrets
  (keys, passwords, the channels' link) left out unless `?secrets=true`.
  `PATCH` lays only what it is given over it, field by field, as the file
  is as it starts: a key, a section, many; `null` takes away what can be (a
  Meshtastic radio's fixed location, a MeshCore one's default scope). `PUT`
  has it be exactly that file. Anything wrong, said, and nothing changed.
  Its clients are not told, as a real radio's are not of another app's
  change; the `drop` scenario has them read it anew. **`/node.toml`** is how
  it is now as its file, secrets and all, to start it so again.
- **`/node/channels`** has its channels, slot by slot; `PUT` and `DELETE` on
  `/node/channels/{slot}` set one and free its slot. On a Meshtastic radio,
  **`/node/channel-url`** is the link to them all and the LoRa settings, as
  the apps share it, and `PUT` sets them from one.
- **`/node/schema`** says what the node's file holds, section by section
  and field by field (its label, type, values, range, unit, whether a
  secret), for a form to be made of it: a Meshtastic radio's from the
  protobufs, so that it follows them.
- **`/chats`** are its conversations as it goes: one for each channel
  set, said anything on or not, as a radio's apps list them, `channel-` and
  its slot, and one for each node it has written to or heard
  from directly, `node-` and its id; what its nodes say and what its
  clients send, each with what became of it (`sent`, `delivered`,
  `failed`). `POST /chats/{chat}/messages` has a node say something there,
  heard by the radio as it would be: on a channel, whoever is given (on
  MeshCore, a contact or any name; on Meshtastic, `me` for the radio
  itself, or a node it does not know); directly, the node, or on
  Meshtastic the radio (`me`) to it; a reply or a
  reaction to a message, by its id. `DELETE /chats/{chat}` forgets one.
  Kept while it runs, and gone with it, as all it is not set to.
- **`/radio`** is how it is besides what it is set to: its clients, how
  many nodes it knows (on Meshtastic, of them, those `unheard`: known by a
  contact a client added alone), how many are favourites, its battery;
  `PATCH` changes what of it can be, as `/radio/schema` says: its battery
  (left out, wandering), and on Meshtastic how busy it hears the channel
  and how much it sends, as its device telemetry tells them, at the start
  and on `telemetry`; on MeshCore how much busier it hears the channel and
  whether repeaters are heard passing on what it sends.
- **`/nodes`** are the nodes it sees, each with its `origin` (`made`, by
  its file, the API or as it starts; `crowd`; on Meshtastic, `added`, by a
  client as a contact and never heard) and how it behaves (see [Its nodes](#its-nodes)). `POST /nodes` makes one, and on `/nodes/{id}`, `PUT` has one be
  wholly as given, `PATCH` changes only what it is given (`null` takes a
  field away) and `DELETE` forgets one, as `/nodes/schema` says a node;
  it marks `bulk` the fields many can be given at once. Made
  or changed, a node is heard at once: on Meshtastic saying who it is and
  where, on MeshCore advertising. Forgotten, a MeshCore radio's clients are
  told, as the firmware tells them, unless `?quiet=true`, as one of them
  forgot it behind the others' backs; a Meshtastic radio's learn of it only
  when they read its nodes again, as there (`drop`).

## fake-meshtastic

A ship of Iain M. Banks' Culture, picked at random as it starts, named and
numbered after it, its number in hexspeak (*Problem Child*, `PRCH`,
`!baadf00d`; *So Much For Subtlety*, `SMFS`, `!deadbeef`…): the same
eleven, so a radio is always one known. Its file names it otherwise
(`owner`), or numbers it, `[fake] id = "!0badcafe"`, as it starts only;
or asks for either at random, `[fake] random = ["id", "name"]`: a number
not the firmware's own nor a ship's, a name as a crowd's nodes are named,
over `owner`; exported so, a file copied is at random again. Two radios
on one broker, or one mesh, each its own number: give it. It sends every part of the
configuration and every module the protobufs know, in the firmware's order,
or only the settings or only the nodes for its special nonces (69420,
69421); answers admin requests, giving a passkey but asking a client for
none, as the firmware asks only another node's admin for it, and takes in
what it is told to change, so that reading it back shows it. Each packet a
client sends is answered with a QueueStatus, as queued, its queue of 16 all
free. What it hears, it learns, as the firmware's node list does from every
packet, whoever is connected: when each node was heard and how, who it
is, where, its device's and its environment's telemetry and its status;
not what is older than what it has, as a history heard back in time. From
firmware 2.8, as its file's `firmware` says, it plays 2.8's slim node list:
the other nodes without where they are or their telemetry, their long names
in 24 bytes, a character cut as `?`s; and, unless only the settings were
asked for, what each node last told replayed after the configuration, as
packets heard then: where each is, its device's telemetry, its
environment's, and its status, in that order, each with an id that changes
only with what it says.

It starts as a radio from the factory: on the NarrowFast preset, firmware
2.8's, its primary channel alone with the default key, and Wi-Fi and MQTT
off (MQTT with the firmware's own broker and login); and seeing no nodes,
as its file gives none. `lab` brings six channels and a few nodes, one of
each role most seen (see [Its nodes](#its-nodes)).

As the firmware does, each client is paced on its own, for as long as it is
connected: a position, waypoint, alert or telemetry within 10 seconds of
its last, a traceroute within 30, or a text within 2 (a reaction among
them) is refused with a QueueStatus, as queued all the same, and a routing
error, `RATE_LIMIT_EXCEEDED`; a traceroute with a notification that says
why too. A traceroute to everyone over more than one hop is refused with a
notification, and a packet id sent again is dropped without a word. One on
a channel it does not have, or disabled, has no key to go with: it is
refused with a QueueStatus and a routing error, both `NO_CHANNEL`. Admin
requests to a node it does not see, or one that does not answer, go
unanswered: the radio gives up on them after two seconds.

What it hears is stamped by its clock (`rx_time`), as are when it last
heard each node and when its own position and telemetry were taken. A
client's time (`set_time_only`) is taken as the firmware's phone time is:
if it knew none better, or again half an hour after it last took one; never
one before its build, 1 January 2026. With no clock of its own (`--clock
unset`) it knows no time until a client tells it, and forgets it as it
reboots: what it hears then has no `rx_time`, and the rest a 0.

Its duty cycle can be spent, as a radio's over the region's limit for the
hour: `radio duty_cycle_wait=12` (or `PATCH /radio` with it), the minutes
until it could send again, and `null` to give it back. Then each packet for
the mesh is refused as the firmware's Router does: a notification,
`DUTY_CYCLE_LIMIT_EXCEEDED`, that says in how many minutes it can send
again, a QueueStatus with `DUTY_CYCLE_LIMIT` and that routing error. What
is for the radio itself, admin to itself included, still goes.

It reads a real MQTT broker as the firmware's downlink does: with its
MQTT module on (`address`, `username`,
`password`, `root`, in its file's `[module_config.mqtt]` or as any client
sets it) and a channel with its downlink on, it subscribes to
`{root}/2/e/{channel}/+` for each such channel, and `{root}/2/e/PKI/+`,
the default broker's root with the region after it, as the firmware has
it. Each packet that comes, opened with its channel's key, is heard
through MQTT, but its own and one heard already through another gateway;
a node not known before is made as heard (`origin` `heard`), as long as
its node list has room (below). `/radio`'s `mqtt` says how it goes. A community's public broker will do:

```toml
[module_config.mqtt]
enabled = true
address = "mqtt.mesh.comunidadeozulo.org"
username = "meshzulo"
password = "zulo4ever"
root = "msh/EU_868"
```

with its primary channel's downlink on, as `PUT /node/channels/0` with
`{"index": 0, "role": "PRIMARY", "settings": {"psk": "AQ==",
"downlinkEnabled": true}}`.

It publishes nothing unless told to which broker, as a fake radio on a
real mesh's broker shows on its map for everyone on it: its file's
`[fake] mqtt_uplink`, its host (or `host:port`), as

```toml
[fake]
mqtt_uplink = "mqtt.mesh.comunidadeozulo.org"
```

or the same in its node's Fake radio settings, which ask first and warn
in sight, or `PATCH /radio` with `{"mqtt_uplink": "<broker>"}` (`null`,
or empty, nowhere). Never a command or a scenario. Named, not just on: it
publishes only while its MQTT module's broker is the one named, so a file
copied to another radio, or its module set to another broker, publishes
nothing, and `/radio`'s `mqtt` says why. Started so, it says so loudly.
On, what its own clients write to everyone on a
channel with its uplink on goes to `{root}/2/e/{channel}/!{its id}` as
its Router sends it, encrypted with the channel's key as long as its MQTT
`encryption_enabled` is, on as the firmware has it; before the first on
each link to its broker, who it is, its node
info, and again if it changes. Never its nodes', a message to one node,
its position or telemetry, nor anything on its own. Its panel says so
while it is on, `/radio`'s `mqtt` too, and each packet is an `uplinked`
event.

With its MQTT module's `proxy_to_client_enabled` on, it never reaches the
broker itself, as the firmware: what it would publish, the same as above
and only as above, it hands its clients as a `mqttClientProxyMessage`,
and what a client hands it back the same way it takes as if from the
broker, as above. Which broker, and over TLS or not, is the client's
business then: meshctl links it to the one its module names.

Its queue to the air can be held short: `radio tx_queue_free=2` (or
`PATCH /radio`), the slots left of its 16. Each packet for the mesh then
takes one, its QueueStatus saying how many are left, and none comes back
until changed. With none left, what goes to the mesh is dropped as the
firmware drops what its full queue has no room for: a QueueStatus with
`res` 32 (its `ERRNO_UNKNOWN`) and nothing else, no routing error. Given
room again, it tells every client unasked, with a QueueStatus for packet
0, as the firmware does once its queue has room; `null` gives all 16.

Its node list holds as many nodes as its board's does in the firmware,
its own among them: an ESP32-S3's by its flash (200 a Heltec V3's, 250
with 16 MB), 120 an nRF52840's or any other ESP32's; or as many as its
file's `[fake] max_nodes` (0, its board's; in its panel, the node's
Fake radio settings), or `radio max_nodes=600` (`PATCH /radio`; `null`,
its board's), says. Full, it makes room as the firmware does for
each node it hears, or is made or brought: the one heard longest ago goes,
one with no key first, never a favourite, one ignored or one whose key was
verified; and from what it hears, it lets one in every 2 seconds at most.
Told it holds fewer, the rest go at once. `/radio` says how many it holds
and keeps. What comes through MQTT leaves a node's signal as it was.

How long each client waits between two packets of a kind can be changed,
for a test to have one refused: `radio pace_text=5` (or `PATCH /radio`),
seconds, `pace_reports` for a position, waypoint, alert or telemetry, and
`pace_traceroute`; `null`, the firmware's 2, 10 and 30.

What its clients send to a channel wanting an acknowledgement gets one
from the radio itself, as it hears a neighbour pass it on. With
`radio channel_relayed=false` (or `PATCH /radio`) none does: after its
tries, some 15 s, it says nobody answered, `MAX_RETRANSMIT`, as the
firmware does. Its own packet back from its MQTT broker, on a channel
with its downlink on, is an acknowledgement from itself marked as come
through MQTT (`transport_mechanism` `TRANSPORT_MQTT`), as the firmware
makes it: someone got it, which stops none of its tries on the air; so,
without a neighbour, a client hears both, that one first.

| Scenario | What it sets up | Undone, what goes |
| --- | --- | --- |
| `chat <slot>` | Five nodes of its own talk on a channel, a message every 1.5 s, as messages come every way: one heard directly, one through a hop, one three hops of three, one two of seven, one through MQTT; when a client writes there, two react to it and the first answers. | Its nodes, and what they said. |
| `past <slot>` | A node of its own heard on a channel over the last year and more, in its order, as days for a conversation to show. | Its node, and what it said. |
| `dms` | Nine nodes of their own, some with long names, say who they are and write to the radio directly. | Its nodes, and what they wrote. |
| `waypoints <slot>` | Two nodes of its own share three waypoints on a channel, as the apps share them: one open to all, fenced by a circle; one locked to who shared it, fenced by a box; one that expires in an hour. | Its waypoints, deleted for everyone by whoever shared them; its nodes. |
| `history <hours>` | A weather station of its own, its telemetry and signal over the last so many hours, as heard then, for charts to show: the same each time for the same hours. | Its node. |
| `storeforward` | A Store & Forward router of its own: its heartbeat and its statistics, then its heartbeat every 15 minutes, as long as it is set up. | Its node. |
| `lab` | Six channels after the primary, in the first slots free, each with the default key: **Iberia**, **Galicia**, **ACoruña**, **Lugo**, **Ourense** and **Pontevedra**; and four nodes around A Coruña, one of each role most seen: **Óscar Pastoriza** (`OSCR`, `!0badcafe`), a client heard directly, by the Quinto Pino in Pastoriza, who answers and takes the radio's key; **Hércules Tower** (`HERC`, `!0dec0de5`), a repeater heard directly, which reads no messages and answers nothing; **Cristina A Coruña** (`CRIS`), a base in Elviña a hop away; and **Agustín Laracha** (`AGUS`), a muted client two hops away. If the six channels do not fit, those that do, and it says so. | Its channels, those still as it left them, and its nodes. |

And its own commands, done at once, with no undo:

| Command | What it does |
| --- | --- |
| `crowd <nodes>` | Many nodes heard, up to 1,000, all over Galicia, each named as people name theirs (a Galician name, a real town, an adjective in English, two of them, `Relay` after a router's) and about its town, among them, as routers where they really are, **Hércules Tower**, **Santiago Cathedral**, **Farum Finisterrae**, **Lucus Augusti**, **Ribeira Sacra**, **Millennium Bridge**, **Combarro**, **Santa Trega**, **Monte Faro**, **Cabeza de Manzaneda**, **Pena Trevinca** and **O Piornedo**, all among the first fifty, none named as a node the radio has already, nor as itself: one in ten nowhere and one in twelve on the same spot as the one before; of every role and many models; directly, up to seven hops away, not known how far, or through MQTT; heard minutes, days, weeks or more than a month ago; none answering. The same for the same number, in place of a crowd before. The link drops to have them read; `crowd 0`, none. |
| `telemetry [<node> [<hours> [stable\|random] \| <key>=<value>…]]` | The radio tells its clients its own device telemetry and how it hears the mesh, as it does now and then (no node, or its own id; only now, as the firmware never tells its past); or a node its own: now, device and environment, at random or as given (`battery=42 voltage=3.9 channel_utilization=5 air_util_tx=1 uptime=3600 temperature=21.5 humidity=60 pressure=1013`, each kind only if one of its values is), or over the last so many hours (as `24h`), every quarter of an hour as heard then (`rx_time` and the telemetry's `time` in the past, for a client to place it by), its battery and warmth by the day, `stable` (the same each time for the same node and hours, as it is if not said) or at `random`. |
| `position <node> [<lat> <lon> [<alt>]]` | A node tells where it is: where it was, or where it is said to be now, which it keeps. |
| `waypoint <slot> <node> <lat> <lon> [options] <name> [\| <description>]` | A node shares a waypoint on a channel, its options first: `icon=🤝`, `radius=` in metres, `expire=` as `1h`, `locked` to who shared it, `notify=enter\|exit\|both`, `box=south,west,north,east`. Undone with the scenario that shared it, deleted for everyone by whoever did. |
| `heartbeat <node> [stats]` | A Store & Forward router's heartbeat, and its statistics if asked. |
| `trace <node> [via <nodes>]` | A node traces its way to the radio, as a traceroute does, through the nodes given or one the radio hears at each hop on the way, a hop not known where it hears none; the radio's clients hear it. |
| `traceroute <node>` | The radio traces a node, as when a client asks it to: the node's answer, there and back as its `route`, `route_back` and `way_back` say, through MQTT if it is heard so, given to the radio's clients when it comes, as an answer to a client's would be; none if the node does not answer. |
| `drop` | The link to every client drops, which reads it all anew. |

It sends its log by syslog as a radio on Wi-Fi does, where its network
settings' `rsyslog_server` says (`host` or `host:port`, 514 if none), set
in its file's `[config.network]` or by any client: a line of RFC 5424 by
UDP as the firmware writes it, named as it names itself (its short name
and the last two bytes of its number, `ZERO_cafe`), of what it says, of
whatever kind, by a thread as the firmware's (`PhoneAPI`, `Router`,
`Main`), and every 20 seconds how its battery is, from `Power`, as debug.
A real radio starts sending it only once it starts again; this one, at
once.

Asked by a client's admin to reboot or shut down after so many seconds,
it does, as the firmware does: a reboot drops every client and closes its
port for 8 seconds, a shutdown until `power on`; a negative number calls
off what was pending. What a client sent before it closed is done all the
same, as a CLI's `--reboot` is.

It reboots 7 seconds after a change saved that the firmware reboots for,
as its admin does: its owner changed; a config, but LoRa (applied live)
and device, power or display unless one of the fields the firmware
checks changed (a device's role, rebroadcast mode or pins; a display's
screen, flip, OLED or mode; a power setting but its ADC); a module, but
the status message and the beacon. A channel set does not. Within an edit
(`begin_edit_settings`) none does; committed, it always reboots. A node
list reset forgets every node but the favourites, if asked or as a base
or router, which keep them always; a factory reset (config or device)
brings it back as it came, named `Meshtastic` and the last four hex
digits of its number, with no nodes; both reboot. With `radio
reboots=false` (or `PATCH /radio`) it only says it would, for a test that
changes settings to keep its link.

With its security settings' `debug_log_api_enabled` on, it sends the
same to its clients too, as LogRecords on their stream, as a radio's
serial console does: over TCP, where a real radio's never does, to try a
client with; reached through a pty, as by serial.

## fake-meshcore

A companion radio, a ship of Iain M. Banks' Culture, picked at random as
it starts (or by its port, `--stable`), named after it and keyed with its number eight times over
(*Just Testing*, `acce55edacce…`; *Sleeper Service*, `feedfacefeed…`).
Its file names it otherwise (`name`), or keys it, `[fake] key` (64 hex
digits), as it starts only; or asks for either at random, `[fake] random
= ["id", "name"]`, as a Meshtastic radio does. It speaks the companion protocol as the
firmware does, keeps its contacts and channels, queues the messages it hears
to be pulled, in the form the last client's DEVICE_QUERY asks for (below
version 3, or with none, the older one), and acknowledges direct messages
sent to it. What it does not
know yet it refuses, as the firmware does a command it lacks. REBOOT, with
`reboot` after it, and its console's `reboot`, say nothing and reboot it:
every client dropped, its port closed for 5 seconds, what it queued lost;
its console's `poweroff` and `shutdown`, until `power on`. FACTORY_RESET,
with `reset` after it, says nothing either, as the firmware turns its link
off before its OK: it formats its file system, every client dropped, and
reboots a second later keyed anew, at random, named after its key's first
four bytes in hex (`1AE68D2A`), as the firmware names itself on its first
start, with no contacts and Public alone; where it is, and what the fake
is told (its battery, echoes, stalls, Wi-Fi or key export built or not),
stay. EXPORT_PRIVATE_KEY gives its private key, unlike the firmware's
with its public key in its second half, and IMPORT_PRIVATE_KEY takes one
so made, its contacts kept, as the node that key is from then on; built
without them (`radio key_export`, on by default), it answers
RESP_CODE_DISABLED to both, as firmware built more securely.
SEND_TELEMETRY_REQ alone tells its own telemetry at once, as the official
app asks for it: its battery and its microcontroller's temperature, with
no sensor besides, as a Heltec V4's; with a contact's key, it asks the
contact's, as SEND_BINARY_REQ's telemetry is, and tells it as it comes.

Every packet it hears it logs raw first (LOG_RX_DATA), as the firmware
does, with its SNR and RSSI: channel texts (and their echoes, `radio
echoes`, on by default), adverts and traces; direct messages, the
acknowledgements of its own, its logins' answers and a room's posts after
them, other answers and paths sent back, each from its contact: straight,
by the way known to it, or flooded through two hops if none is known. What
is sealed in them it makes up, as only the radio could open it.

Its own settings change as the firmware's do, each checked as it checks
them. Its contacts are kept as a client writes them, byte for byte: their
flags, a favourite among them, their path's length byte (its hash size in
the top two bits) and its bytes, when they changed, as given or now; and
each can be read alone by its key. It lists them as the firmware's loop
does, one at a time, answering first any command that comes meanwhile: its
start says how many it has, all of them, its end the newest change among
those listed, and a second listing asked for while one goes is refused
(BAD_STATE). A channel text goes only plain, on a slot under 40, an empty
one among them, cut to 160 bytes with the radio's name before it. Its clock
starts an hour behind, as a radio's does after a power cut, unless told
otherwise (`--clock`), and a client sets it only forward, as the firmware
has it. With no clock of its own (`--clock unset`) it counts from the
firmware's date as it boots, 15 May 2024, as a board without one does.
As it reboots, the firmware sets it by its contacts, a second after the
newest of them changed, a clock of its own too, back as well: from there
it counts, and to there a client's time is lost. Contacts are added, removed and
their paths reset; channels set and emptied, each with its secret, Public alone at first, as
the firmware has it;
its adverts only printed. Its tuning, auto-add, path hash size and default
flood scope are kept as the firmware keeps them. It has a GPS, off at first:
on, it says it is at the Tower of Hercules, whatever it was told, until it
is off again.

Its own console (RUN_CLI_COMMAND) answers as firmware 1.19's companion
does, word for word, checking what it is given as the firmware does, and
changing what the protocol's own commands change: `ver`, `board`, `get` and
`set name`, `set pin`, `get` and `set ble.name`, `get` and `set tz.offset`,
the Wi-Fi's (`wifi.ssid`, `wifi.pwd`, `wifi.enabled`, `wifi.clear`,
`wifi.status`, `wifi.ip`; what is set joined only as it reboots, as the
firmware says, "reboot to apply"); its radio's, `get` and `set` `radio` (`freq,bw,sf,cr`),
`freq` (only `get`), `tx`, `af`, `dutycycle`, `rxdelay`, `txdelay`,
`direct.txdelay`, `cad`, `int.thresh`, `agc.reset.interval`, `multi.acks`,
`path.hash.mode` and `radio.rxgain`; its GPS's, `gps`, `gps on`, `gps
off`, `gps fix`, `gps period`, `gps once`, `gps firstfix`, `gps sync`, `gps
fix_stats` and `gps diag` (its figures made up); a Heltec V4's own, `get`
and `set` `radio.fem.rxgain`, and `adc.multiplier`; its screen's, `get` and
`set` `ui.*` (`show_clock`, `auto_off_delay`, `backlight_delay`,
`backlight_on_keys`, `backlight_on_msgs`, `auto_off_blank`,
`auto_off_keep_msgs`, `max_partial`, `nd_name`, `gps_action`); and
`reboot`, `poweroff` and `shutdown`. A line tagged `xx|` has its answer
tagged so too; any other, "Unknown command", as a V4 built so answers
`gps guard`, `gps fence`, `gps ref` and `buzzer`, and as `clock`, which
only repeaters and rooms know.

It starts as a radio from the factory, with Public as its only channel, and
keeping no contacts, as its file gives none: `lab` brings six channels and a
few contacts, one of each kind (see [Its nodes](#its-nodes)).

| Scenario | What it sets up | Undone, what goes |
| --- | --- | --- |
| `chat <slot>` | Four people talk on a channel, a message every 1.5 s, as MeshCore clients write, `NAME: text`, heard passing through repeaters; one reacts to another, and when a client writes there, one answers it. | What they said. |
| `lab` | Six channels after Public, in the first slots free: **#Iberia**, **#Galicia**, **#ACoruña**, **#Lugo**, **#Ourense** and **#Pontevedra**; and six contacts around A Coruña, one of each kind: **Óscar Pastoriza**, a companion heard directly, by the Quinto Pino in Pastoriza; **Cristina A Coruña**, a companion heard directly; **Agustín Laracha**, a companion two hops away; **Hércules Tower**, a repeater heard directly; **Coruña room**, a room a hop away through the tower, with posts of its own, `room` its guests' password, its clock behind and regions of its own; and **Farum Finisterrae**, a sensor a hop away through the tower. If the six channels do not fit, those that do, and it says so. | Its channels, those still as it left them; its contacts, and the room's posts. |

And its own commands, done at once, with no undo:

| Command | What it does |
| --- | --- |
| `advert [chat\|repeater\|room\|sensor] [direct]` | A node not known before advertises, a companion if no kind is given, named as people name theirs, flooded: one copy through two repeaters, another through one; `direct`, heard straight from it, once. With no way to it known, as the firmware adds it. The radio takes it as the firmware does: only told of, not added, if its kind is not added by itself or it is further than the hops allowed; added if there is room; in place of the contact changed longest ago, never a favourite, if full and allowed to overwrite one, saying that one is gone; and if not, told of, and the radio says it is full. |
| `crowd <contacts>` | Many contacts, all over Galicia, named and placed as the Meshtastic crowd is (`Repeater`, `Room` or `Sensor` after what is not a companion), as many as asked for and the radio has room for, up to its 350 in all: six in ten companions, a quarter repeaters, the rest sensors and rooms; one in ten nowhere; a path known to most; heard minutes, days, weeks or more than a month ago; none answering. The same for the same number, in place of a crowd before. The link drops to have them read; `crowd 0`, none. |
| `trace [<repeaters>]` | Someone else's trace heard going by, raw, along the repeaters given (by name, `via` between if wished), three made up if none. |
| `drop` | The link to every client drops, which reads it all anew. |

How it goes, rather than what it is set to, is changed through `PATCH
/radio`: its battery, at a voltage it says when asked (4200 mV or more, as
on USB; under 2000, as with none it can measure; `null`, wandering a little
each time); how much busier it hears the channel, up to 95%, as its
airtime says; what went wrong, as its figures say (`errors`, the firmware's
err_flags, a bit each: 1 out of packet buffers, 2 channel too busy to
send, 4 radio stuck out of receive, 8 restarted by its watchdog, 256 a
malformed text); whether repeaters are heard passing on what it sends on a
channel; and the commands it holds before answering them, its link doing
nothing else meanwhile, as the firmware's loop takes one frame at a time,
for a test to have later ones wait behind them (`stall`, also in its file's
`[fake]` and as `radio stall=…`): those of a command, by the firmware's
name or as `0x1e`, or starting with a raw prefix in hex, or both, for so
many milliseconds, so many times or always, as
`CMD_GET_CONTACT_BY_KEY/1e41:17000*1` in short, a comma between, or
`[{"code": "CMD_GET_CONTACT_BY_KEY", "raw_prefix": "1e41", "ms": 17000,
"times": 1}]`; `null`, none. A room's posts are said in its conversation: whoever is given posts
there, sent to the radio once it is logged in.

## Its nodes

The nodes a radio sees, in its file's `[[fake.node]]` and through the API,
are ordinary: none is special, and each behaves as it is set to. Told
none, a radio sees none, as it starts empty; the `lab` scenario brings a
few.

- **fake-meshtastic**: each node says who it is (`long_name`,
  `short_name`, `hw_model`, `role`, `unmessagable`), how it is heard
  (`hops_away`, `via_mqtt`, `snr`, where it is, and when: `heard`, so long
  ago, as `10m` or `3d`, or `last_heard`, in seconds since the epoch; now if
  neither), what it last told (`battery`, `voltage`, `temperature`,
  `humidity`, `pressure`), for a history the same each time, and how it
  behaves:
  - `answers`, `always`, `sometimes` or `never`, as a node reached, now and
    then, or not at all: what it is asked for (who it is, where, its device
    telemetry, environment and local stats, its neighbours, traceroutes
    through one node at each hop on the way), direct messages acknowledged, admin
    requests. Within one to six seconds; sometimes, four times in ten not at
    all and otherwise within up to 26 seconds. One nowhere (or at 0, 0),
    asked where it is, says nobody answers (`NO_RESPONSE`), as the firmware
    does with no fix or sharing it on no channel.
  - `limits`: whether it keeps from answering its node info more than once
    a minute, and its position or neighbours once in three, as a node does.
  - `admin`: whether it takes the radio's key as an admin key. Then it
    answers admin requests sealed to it with settings of its own, the
    radio's as they were but for who it is, and takes changes to them with
    the passkey it gave out, keeping its own list of nodes as the firmware
    does; else it says the key is not one of its own.
  - `firmware`, `new` or `old`: from before status messages, asked for its
    own as its admin, it answers nothing.
  - `route`, the nodes a traceroute to it goes through, by their ids, in
    order, and back the other way round; none, a node the radio hears at
    each hop on the way, the same each time, and a hop not known
    (`!ffffffff`, its SNR -128, as the firmware marks it) where it hears
    none; `!ffffffff` given is a hop not known too. `route_back`, the way
    back, the same way turned round if not given; `way_back` off, its
    answers tell no way back at all, as an incomplete trace. Answers from a
    node heard through MQTT (`via_mqtt`) come through MQTT.
  - `favorite` and `ignored`, as a client marks them: a favourite is never
    dropped to make room in a full node list, and what an ignored node says
    is dropped. Left as they are when a change does not say them; clients
    see them when they read the nodes again (`drop`), as on the radio.
- **fake-meshcore**: each contact says who it is (`id`, its key, one as random as a real
  one looks made up if none, the same every time; `name`, `kind`), how it is
  reached (`path_len`, its hops, a path made up of them; or, as the
  firmware keeps it, `out_path_len`, its length byte, and `out_path`, its
  bytes in hex; or `out_path` as its hops, a list of the repeaters' keys, a
  scenario's `{alias}` among them, of which it takes `path_hash_size`
  bytes, 1, 2 or 3 as the firmware's path hash modes, its length byte made
  of them), where it is, `favorite` (or all its `flags`), when it
  changed and advertised (`last_modified`, `last_advert`, now if not
  given), and how it behaves, as its
  kind has it: a **companion** acknowledges direct messages, writes
  nothing on its own, as no node does unless told to (`say`, a scenario),
  and asked for its telemetry, tells what it shares with the radio in
  `shares_telemetry` (`base`, `location`, `environment`, a comma between;
  none, by default, as from the factory, and nothing without `base`);
  with `console` there too, it runs the radio's commands on its console
  and answers, as firmware 1.19 does for a contact it lets;
  a **room** takes its `admin_password` and its
  `guest_password` (to write), lets in to read with any other unless
  `strict`, and after a login sends the posts the radio does not have; a
  **repeater** or a **sensor** takes its `admin_password`, its
  `read_only_password` (none, by default) to read, as firmware 1.19 has, and
  its `guest_password` (none, by default) as a guest's, and logged in as its
  admin, its console answers, a room's too: its settings kept and changed
  for real from a factory repeater's (`get`/`set` of its name, where it is,
  its owner, adverts, radio, repeating and passwords, `password`,
  `powersaving`; with `gps`, a board with one, its GPS, how often and how
  long at first it looks, and its battery reading's multiplier, as a
  T-Beam's; without, the errors a board without them gives), errors as
  the firmware words them, its local adverts
  turned off below an hour by any change, nothing said to `reboot`, and the
  `xx|` prefix a companion sends a command with said back before its
  answer. Its access list starts with the radio as its admin and a
  companion it keeps to read (a sensor's, told its low alerts), its admin
  is told it by request, and `setperm` changes it as the firmware does: in
  by a whole key, out by a guest's bits and any start of one, `Err - …`
  otherwise. Its regions, those in `regions` under the wildcard to begin
  with, are a tree its console's `region` commands read and change as the
  firmware's do (`put`, `remove`, `allowf`, `denyf`, `home`, `default`),
  the tree said cut at 159 characters; `region save` makes those it floods
  in the ones it tells when asked. Logged in to read at least, it takes a
  subscription to its telemetry, as 1.19 does, for an hour at most and only
  with a region to send it in, its first in `regions` that is not `*`; then
  it reads its sensors once a minute, its voltage and temperature moving
  slowly up and down, and sends them each time one watched moves further
  than asked, and the first time. `answers` off, it does none of it; `missing`,
  it is listed but not found to log in to, as behind a splitter. Its
  `route`, the keys of the repeaters a path discovery to it finds, in
  order, and back the other way round; none, through a repeater it keeps
  no contact for and Hércules Tower. A repeater's or a room's `regions`, a comma between, and
  how far behind its clock is (`clock_behind`, as `900d`).

The scenarios do not count on any of them: what they need, they bring.

## A node's file

A TOML of what the node is when the radio starts: its name, channels, LoRa,
position, every setting a real node has; and a `[fake]` section of what
only a pretend radio has (its ports, its model, the firmware it says it
runs, where its API listens, whether it serves one client at a time, as a
real radio's TCP API does, in `one_client`, a directory of scenarios as
files, in
`scenarios`, and what is done as it starts, in `[[fake.start]]`, each a
`scenario` and what it takes, by name, as the API takes them, or `do` and
a command, as the command line takes it). Only what it gives changes; the
rest is as the radio has it. A key it does not know, or a value that is
not one, stops the radio, saying which and where.

## A scenario's file

The radios' own scenarios are such files, in
[`scenarios/meshtastic`](scenarios/meshtastic) and
[`scenarios/meshcore`](scenarios/meshcore), built into them: to read as
examples. Another can be written as a TOML, in the directory `[fake]
scenarios` names (where the node's file is, if not whole), and set up as
those of the radio are: with `run`, through the API and the panel, which
lists them first, apart, the only group open the first time. Its `name`
and `help`; what undoing it takes away, in `undo`; what it takes, each an
`[[arg]]` with its `name`, `type` (`slot`, `integer` and `decimal` with
their `min` and `max`, `choice` with its `values`, `word`, `text`, `node`
or `nodes`), whether `optional` and its `help`; the channels it brings,
each a `[[channel]]` as `PUT /node/channels/{slot}` takes it, in the first
slot free (none free, it says so), taken away when it is undone only if
still as it left it; the nodes it brings, each a
`[[node]]` as `[[fake.node]]` has them and `as` the name its commands call
it by; commands at times from when it is set up, each a `[[step]]` with
its `at` (as `1.5s`, `2m`, `1h`; at once, if not said), `every` and
`times` to do them again (until it is undone, if no times are said), and
`do`, a command or a list of them; and commands done when something
happens, each an `[[on]]` with its `do`: a client writes in the
conversation it `heard` (with words it `contains`, any case, if given), or
a client connects (`connected = true`), `after` so long if wished (a client
connecting has its configuration to read first: `3s` does). In what it
does, `{name}` is what an argument was given, or a node it brought by its
`as`; when a client wrote, `{text}` what it wrote; when one connected,
`{client}` where from. All it brings, nodes and what they say, is its run's, and goes when
it is undone; a command that goes wrong is said, and the rest goes on.

```toml
name = "hello"
help = "Two nodes greet each other on a channel, and answer a client."

[[arg]]
name = "slot"
type = "slot"

[[node]]
as = "ana"
long_name = "Ana"
hops_away = 1

[[step]]
at = "1s"
do = "say #{slot} as {ana} hello, anyone?"

[[on]]
heard = "#{slot}"
do = ["reply #{slot} as {ana} I read you: {text}"]
```

- **fake-meshtastic** takes the shape of what the official Meshtastic CLI
  exports (`meshtastic --export-config`, a YAML): `owner`, `owner_short`,
  `channel_url`, `canned_messages`, `ringtone`, `location`, and each
  section of `config` and `module_config` with its fields as the CLI writes
  them, in camel case (snake case is read too), keys marked `base64:`. A
  real node's export turned into TOML by any tool reads as is, and the
  pretend radio starts as that node. Its sections are laid over the radio's
  own field by field, as the CLI's `--configure` lays them over a real
  one's.
- **fake-meshcore**: MeshCore exports no settings of its own, so its file
  names and words them as meshcore-cli's `set` does: `name`, `lat`, `lon`,
  `tx`, `repeat`, `manual_add_contacts`, `multi_acks`, `telemetry_mode_base`,
  `telemetry_mode_loc` and `telemetry_mode_env` (`never`, `device`,
  `always`), `advert_loc_policy` (`none`, `share`), `path_hash_mode`,
  `autoadd_config`, `default_scope`, `[radio]` (`freq` in MHz, `bw` in kHz,
  `sf`, `cr`), `[tuning]` (`rx_delay`, `af`) and `[[channels]]`, slot after
  slot (a hashtag channel's secret from its name, a private one's given in
  hex). Its `[fake]` also takes `battery`, in millivolts.

`examples/meshtastic.toml` and `examples/meshcore.toml` have every kind of
key, their values made up. Mind that a real node's export carries its Wi-Fi
and MQTT passwords and its keys: keep it out of the repository.

## How they are made

`src/lib.rs` holds what both share: how a radio is started, its clients
served, what it says, the time and chance; `src/chats.rs`, the
conversations it keeps as it goes; `src/scenarios.rs`, how a scenario is
declared, checked and written as the line a radio does, and the runs set
up; `src/stories.rs`, scenarios written as files, and how they are run;
`src/api.rs`, the API, each radio a `Fake` to it; `src/commands.rs`,
the commands, done through it; and `src/panel.html` the panel on it.
Each radio is a binary in `src/bin`, in
modules:

- **fake-meshtastic**: `radio` (what it is set to, and what it hands its
  clients), `file` (the node's file), `scenarios` (what it can have set up),
  `api` (it, as the API reaches it), `schema` (its file, field by field),
  `nodes` (the nodes it sees, made and changed), `behaviour` (how each
  answers what it is asked, and is administered), `crowd` (many nodes),
  `link` (its clients), `control` (the scenarios set up, and undone),
  `talk` (a node saying something).
- **fake-meshcore**: `radio` (what it has and is set to), `file` (the
  node's file), `scenarios` (what it can have set up), `api` (it, as the API
  reaches it), `made` (its contacts, made and changed), `commands` (what it
  answers each command), `frames` (the frames it sends, made, and what is
  read from those it gets), `nodes` (what its contacts do as their kind
  has it: a room's posts, a repeater's console), `crowd` (many contacts),
  `link` (its clients), `control` (the scenarios set up, and undone),
  `talk` (someone saying something).

## What to know

- **One queue for every client.** The MeshCore radio hands each message it
  queued to whichever client pulls it first, as the firmware does: a second
  meshctl connected to it takes them from the first.
- **The MeshCore radio seals with meshctl's own code.** Its packets are made
  and read with `meshctl_core::meshcore::raw`, the code it tests: a mistake
  there would be made on both sides and go unseen. That code was checked
  against the firmware's `MyMesh.cpp`; a change to it has to be checked
  there too.
