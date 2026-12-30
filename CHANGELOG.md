# Changelog

What each release brings. Until 1.0, a release may change the interface, the
API and the database; each one carries the database forward, as far as it can.

## 0.26.1 (2026-12-30)

- A Meshtastic direct message no longer shows as through MQTT, nor on its
  way, only because the radio's own copy came back from the broker: a
  radio with MQTT on uplinks every direct message. Through MQTT is now only
  when the one it went to acknowledged it so.
- A Meshtastic direct message the one it went to has not acknowledged in a
  minute shows as unconfirmed and can be sent again. Before, one a node
  passed on stayed on its way for good, with no way to send it again.
- The map no longer draws every node anew every five seconds: only those
  that moved, changed or went are touched. With hundreds of nodes, the map
  of a phone no longer stutters every few seconds.

## 0.26.0 (2026-12-29)

- Removing a radio is quick again. Six of the database's links had no
  index, so removing one that had heard a lot, which takes its channels
  and packets with it, took longer the more it had heard: minutes on a
  phone, long enough to fail on a busy database. A migration adds them.
- Removing a radio is done to the end even if the app goes to the
  background halfway; before, meshctl could forget it and still keep it
  connected until restarted.
- The radio's editor says it is removing it while it does, and why if it
  fails, instead of closing the dialog and showing nothing.
- The character counter beside the chat box keeps its width, so the box
  no longer moves as it goes from 9 to 10 or from 99 to 100.

## 0.25.1 (2026-12-26)

- Saving a radio's settings checks only what changes. A value the radio
  had already, out of meshctl's limits, refused any change beside it: a
  MeshCore node with a long name could not be renamed, as the Bluetooth
  name its firmware makes of it is over the 31 bytes one set takes; nor
  could a Meshtastic radio on a preset meshctl does not have its region
  take change anything else in its LoRa settings.
- When the radio, or meshctl, will not take a setting, the MeshCore and
  Meshtastic forms say which one to check. The API says it in its error's
  `setting`, with `invalid_settings`.
- The radio's own node in the foot of the channels bar keeps its name on
  one line, cut short if long, rather than leave its last word alone on
  a second one.

## 0.25.0 (2026-12-23)

- A MeshCore radio's regions can be added by hand, besides those its
  repeaters say when searched for: to try one, or as a repeater may hear
  the radio and not be heard by it. The radio's settings add them, and
  take them away, under the regions nearby; they are offered beside those
  found, for the radio's default, in a channel's editor and in a chat's
  region menu, marked with a pencil instead of how many repeaters serve
  them. One a repeater says shows once, as found. Chosen, the chat says
  it was set by hand, and the warning that what is sent goes nowhere
  becomes one that a repeater not heard may repeat it.
- The API tells them in the regions' `manual` and sets them with `PUT
  /radios/{radio}/meshcore/regions/manual`. The database keeps them in a
  table of their own, gone with the radio.
- Meshtastic's protobufs as of now. A radio's network settings show and
  keep the one more web origin firmware 2.8.4 lets use its web API:
  saving that section, or any change to it, sent it empty before, and the
  radio dropped it.

## 0.24.9 (2026-12-20)

- On Android, the notices of a radio's link lost and back go in a channel
  of their own, Radio connections, so they can be silenced, or turned
  off, in Android's settings without the messages'. Until then it is as
  before.
- Another radio picked, a Meshtastic radio's channel with no name no
  longer goes by "Channel 0" for a moment: it keeps the preset's name it
  went by until the new radio's channels come.

## 0.24.8 (2026-12-19)

- The radio's own page shows its clock among its figures: its time by the
  browser's time zone, or by UTC if it tells none, its date below, and
  how far behind or ahead it is when it is off by more than a minute, or
  that it has no time at all. Clicked, that sets it to meshctl's time; a
  MeshCore radio ahead cannot be set back, and says so instead. The
  figures go two by two when they do not fit in one row.
- meshctl keeps the radio's clock on time. A MeshCore radio's is read on
  connecting, as before, and now every hour too, and set if it is behind.
  A Meshtastic radio's is told by what it dates the packets it hears by,
  and meshctl sets it, as the official apps do, a while after connecting
  and every hour, only if it has no time or is a minute or more off: one
  set by NTP or GPS is left as it is. No radio is set while the computer
  meshctl runs on reads a date before 19 December 2026.
- The API tells the radio's clock in its status and as an event, and the
  `sync_clock` action sets it.
- The fake radios start with their clock off (`--clock -2h`, `+3d`), or
  with none of their own (`--clock unset`), and change it as they run; the
  Meshtastic one takes a client's time as the firmware does, and the
  MeshCore one, as it reboots, starts from its newest contact, as its
  firmware does.

## 0.24.7 (2026-12-17)

- The apps open the links in messages, and any other site's, where the
  system opens them: in the browser, or in the app they belong to, as a
  Telegram channel's in Telegram. On Android they opened inside the app, in
  place of the panel, and a link that goes on to an app, as Telegram's,
  ended in an error page; on a desktop they did not open at all.

## 0.24.6 (2026-12-15)

- Automatic replies answer again after meshctl starts with a radio that is
  ready at once, as one behind a splitter is: they waited to see it ready,
  and it was ready before they listened, so they never answered until it
  connected again. The notices of a radio going down and coming back, and
  of waypoints shared, missed it alike.

## 0.24.5 (2026-12-15)

- The list of nodes is filtered in one place, the same on both meshes: a
  Filters button beside the search, in place of the reach tabs, opens how
  the nodes are reached, how lately they were heard, their kinds, and
  whether only the radio's are shown, those with no name hidden, or the
  ignored shown. On MeshCore the reach is the route the radio keeps:
  direct, through repeaters or none. Each filter in use is a chip under
  the search that takes it away. On the phone, one button opens the order
  and the filters together, from below.
- The ignored nodes are hidden from the list and the map, and not counted,
  unless the filters show them.

## 0.24.4 (2026-12-14)

- The map's legend switches its entries on and off: a click on one takes
  its nodes away from the map, and another brings them back. A node goes
  once any of its entries is off, so a router two hops away goes with
  routers and with "1–2 hops"; the radio's own, the node picked and those
  of a route shown always stay. What is off is kept for each mesh, and the
  legend's fold button turns to the accent while something is.

## 0.24.3 (2026-12-14)

- On the phone, a radio's icon in the heading and in the list of radios
  sits in the middle of its button, rather than raised, and an emoji
  picked for it is as big as on the rail.

## 0.24.2 (2026-12-14)

- On MeshCore, the list of nodes' last column is called Type and sorts
  by what each node is: companions, repeaters, rooms and sensors, by name
  within each. It sorted by hardware, which MeshCore tells of no node but
  the radio itself, leaving them in no order to be seen.

## 0.24.1 (2026-12-14)

- The avatar of whoever spoke on a MeshCore channel opens their page as
  soon as a node of theirs is known, even if their advert came after the
  message: the node was looked for only as the message came.
- The emoji picker draws the ring of the one focused whole, also in its
  corners, which its scrolling cut.
- An emoji picked by mouse no longer takes the focus from the chat's
  field: return sends, as it does there, rather than writing the emoji
  again, and closes the emojis. Reached by tab, return still picks it.
- Tab goes from the chat's field to the share button and then to the
  emojis', as they stand, and not the other way round.

## 0.24.0 (2026-12-12)

The remote administration of MeshCore nodes grows: their neighbours, their
access list beside their access, and each field only where its firmware
heeds it. Rooms keep their routes, and chats their unread count.

### MeshCore administration

- A repeater's Neighbours: whom it hears straight, at what SNR, coloured
  as a ping's, and how long ago, to have it forget one or every one.
- A node's access list comes right after Access in its menu, each screen
  linking to the other: the passwords, saved together, and the radios let
  in with none, each change at once.
- Each role shows only the access fields its firmware reads: a repeater's
  and a sensor's guest and read-only passwords, a room's own password and
  whether anyone else may read; their words say what an empty one does,
  and that a radio in the access list comes in with none.
- The eye beside a password brings the one the node has; the admin's,
  never said, is seen only as it is typed.
- A login with no password, let in by the access list, no longer takes
  the place of the password kept for the node.
- The path hash size is picked by its bytes, each saying how many hops
  fit, as in the radio's own settings; a choice whose labels are long is
  a list, not a pill to scroll sideways.
- An interval at zero says what it means: a GPS looking all the time, its
  first fix with no limit, the gain reset off.

### Routes

- A post to a room whose login was lost, as when it restarted, logs in
  again along its route, rather than forgetting a route that was fine and
  flooding.
- A node no longer shows no route and its route at once: a message come
  by a route left it with no hops.
- A direct message keeps the region it floods in only if it flooded.
- A message's routes tell its sender's tries apart, "Try 1", "Try 2",
  rather than showing one twice.

### Chats

- A chat opened with unread messages keeps its count until it is placed
  on them, then counts down as they are seen.
- The unread badges keep their width as their count changes.
- A #name channel is shared with its # in its name and its region, as the
  official links have it.

### Guide

- How a MeshCore node is administered, what its access list is for, and
  how long a route it learned lasts.

## 0.23.4 (2026-12-11)

- A chat opened with many unread messages shows the line where they start
  near the top again: the previews of the links over it, and their
  images, came after it was placed and pushed it out of sight. What grows
  over what is being read now leaves it where it is.
- Coming back to a chat no longer reads it all at once: a link preview
  already known took it to its end as it was drawn, past the unread line.
- A route asked of a MeshCore repeater, room or sensor the radio knew no
  way to is found by the login it needs, which comes back with it: no
  search goes after it, flooding the mesh again, which, unanswered, said
  the request had no answer with the route in sight.

## 0.23.3 (2026-12-11)

- A node the radio no longer has, which meshctl alone keeps, offers only
  what the radio does with it. Its page marks it beside its name, as the
  list does. On Meshtastic too it is added back to the radio from its
  page, its chat or its row, with its name and key, kept as a favourite
  as the firmware does. Until then, what the radio would not do is not
  offered: on MeshCore anything sent to it; on Meshtastic a message, a
  favourite, silencing it, telemetry and admin, which went nowhere or
  marked it here alone. Traceroutes, positions and node info still go,
  and its answer brings it back.

## 0.23.2 (2026-12-11)

- The MQTT module's address, user, password and root are taken without
  spaces at their ends: a space pasted along, which does not show, had
  the broker turn the radio away, "not authorized".

## 0.23.1 (2026-12-11)

- An automatic reply answers the same node again after a minute in a
  direct message, which reaches only them, and still after five minutes
  on a channel, each counted apart: answering one no longer holds the
  other back. The guide says so.
- MeshCore reactions name their message as MeshCore One does: on a
  channel by what follows the first colon, every kind of space trimmed;
  in a direct message by the text as it came. A reaction to a sender
  named with a colon, to a text ending in a no-break space, or to a
  direct message with a space at an end, now links, both ways.

## 0.23.0 (2026-12-10)

Maps to see with no connection: what was seen is kept, and whole zones
can be downloaded for a hike with no coverage.

### Offline maps

- The daemon fetches the maps' tiles, OpenStreetMap's and OpenFreeMap's,
  and keeps them on disk, so what was seen can still be shown with no
  connection: 500 MB by default, the least lately used going first. When
  part of a map cannot be shown, never seen before, a notice says so.
- Zones of OpenFreeMap's vector maps are downloaded from the new Map page,
  a place found by its name, its outline the zone, or one drawn on a map
  point by point. Each with its detail, size and age, to be seen, updated
  or removed.
- As OpenFreeMap allows: up to 3,000 tiles a zone, a large one with less
  detail; up to 50 MB a download, a heavier zone left incomplete, saying
  how many tiles are left, and "Continue" fetching the next part; one at a
  time, each started by whoever wants it.
- Zones are seen on vector maps: the map turns vector as a download ends.
  With no connection, closer in than a zone was downloaded, the map shows
  the zone's detail and says so.
- On Android a download goes on with the app in the background, with a
  notification of its progress.
- Where vector maps cannot be drawn, with no WebGL 2, or where one once
  brought the app down, as some phones' graphics drivers do, neither the
  map type nor offline maps are offered, and OpenStreetMap's tiles are
  shown, as is said over the map.

### Settings

- A Map page, between Notifications and Data: the map's type, theme and
  colours, moved there from Appearance, and its offline zones. Data has
  the room the maps may take, how much they take, and forgetting them.

### Interface

- Notices are snackbars: their words, then "Dismiss" and what they offer,
  in words, on one line while they fit. The map's are said over the map
  alone.
- Strips of tabs that do not fit, as a radio's settings' on a phone,
  slide sideways under a finger, faded at an end that hides more, rather
  than squeeze their words.
- With a mouse, a message's buttons stand just over its top right, clear
  of its time, hops and status, and are not shown when its top is out of
  sight.
- The details of one of ours on a MeshCore channel say what its mark
  says: carried by so many repeaters, by none, or waited on.
- A MeshCore contact of a type meshctl does not know is "Unknown", not a
  number.
- The guide has a section on offline maps, and tells the fixed limits
  automatic replies keep to.

### API

- `/maps/osm/{z}/{x}/{y}` and `/maps/openfreemap/{*path}`, the maps'
  tiles through the daemon, `504 map_unreachable` when not kept and not
  reached, `map_zone_shallow` past a zone's detail; `MapsReachable` over
  the events.
- `/maps/search`, `/maps/zones`, `/maps/zones/plan`,
  `/maps/zones/{id}` and `/maps/zones/{id}/update`; the zones' changes
  over the events.
- `/storage/map-cache`, the room the maps may take, and forgetting them.
- `MESHCTL_OSM_URL` and `MESHCTL_OPENFREEMAP_URL` change the maps'
  sources.

## 0.22.2 (2026-12-10)

- "Trace again", on a node's card on the map, goes as a first trace
  does: the route before is no longer shown while the new one is traced,
  the button says "Tracing…" and the notice above tells of it until the
  answer comes, or that it did not.
- While the radio keeps from tracing another route, the map's buttons to
  trace wait, filling up, as on the node's page; one the radio would not
  send is said why in the map's notice.
- Picking a node on the route shown, one of its hops or the radio's own,
  opens its popup and leaves the route there; one off it takes it away as
  before.
- About tells of a newer release with one button, centred: "Download the
  new version", with its number.

## 0.22.1 (2026-12-09)

- "Trace again", on a node's card on the map, shows the new route as its
  answer comes: it did not when the node's route was hidden, or when one
  from its history had been picked to be shown.

## 0.22.0 (2026-12-09)

The radio's messages searched, notifications sent on to services on the
web, and a moving node's track on the map.

### Search

- "Search messages", among the radio's pages, looks for words in all its
  messages, as writing pauses, minding neither case nor accents: a piece
  of three letters or more of any word is found, in any language. `/`
  goes to it from anywhere nothing is being written.
- What it finds goes by conversation, the newest first or the most
  relevant, each message with its author and the words marked. Chips
  narrow it to some channels, rooms or direct conversations, and to an
  author: a node, or, on MeshCore channels, the name a sender gave.
- A message found opens its conversation around it, ringed a moment; the
  search stays as it was left, to go on through it.
- A conversation reads on as it is scrolled, older messages past the
  newest 200 it was limited to, and newer ones while away from the end;
  "Go to the latest" goes back there.
- `meshctl search` does the same on the command line, in every radio when
  none is said.

### Notifications

- Destinations: notifications go, besides the apps and the panel, to as
  many services on the web as wanted, whether notifications are on there
  or not. A generic webhook, which gets a fixed JSON; Discord, Slack,
  Telegram and ntfy; or a custom one, with the fields picked under the
  keys given, fixed ones, other headers and its method. A generic or
  custom one may be let in by credentials or a token.
- Each is told of the kinds of news it is set to be, messages, waypoints
  or the system's, with what messages say or not, of every radio or those
  picked. One that fails is tried twice again, and how it last failed is
  shown; one can be tried as written, saved or not, and a Telegram bot's
  chat is found on a button.
- A radio's link down for two minutes is notified of, and once it is
  back, wherever a MeshCore radio full is.
- The guide tells of each service, and the JSON a generic one gets.

### Map

- A node that moved has a button over the small map on its page that
  shows its track on the map: a line in its colour fading back to the
  oldest, a dot on each place telling when, over as long as the map shows
  nodes heard, or a day. It comes from what is kept already: the
  positions sent on Meshtastic, the adverts on MeshCore. It stays until
  the same button takes it away, or the node is forgotten.
- A click on the PNG map no longer shows its focus ring, as after a key
  to reload the page or back from another tab; Tab and the arrows still
  do.
- On the vector map, waypoints and a coverage's site go under the nodes,
  as on the PNG one, rather than over them.

### Settings

- Once a section's change is read back, the panel says the node has it,
  or which settings it did not take, as one it clamped or ignored.
- A Meshtastic radio's log goes after its security in the device tab,
  rather than last.

### Interface

- The radio's pages in the sidebar have each the icon its tab has on a
  phone.
- The about window looks for a newer release on a button, and only then:
  it says this one is the latest, or which is newer, with the way to
  download it.

### Apps

- The desktop app looks for radios by Bluetooth with every adapter that
  is on, not the first alone, and reaches one by the adapter that hears
  it best, then the next; looking takes four seconds instead of eight.
  Windows goes as before.
- The guide tells how to pair a radio with `bluetoothctl` on Linux, when
  the system's settings never ask for its PIN.

### API

- `GET /radios/{radio}/messages/search`, and messages read after one or
  around one; the messages kept before are indexed on upgrading.
- `/notifications/targets`, the destinations, with
  `/notifications/targets/test` to try one and
  `/notifications/telegram-chats` to find a bot's chats.
- `GET /radios/{radio}/nodes/{node}/track`, a node's track, and `PUT` on
  it, whether the map draws it; a radio has `map_tracks`.
- All of it in one migration, 0024.

## 0.21.1 (2026-12-08)

- A coverage reaches 100 km, rather than 50: from a hill, LoRa goes well
  past. Without a radius, the farthest heard is looked for out to 100 km
  too. The first wide coverage in a place fetches some 40 MB of terrain,
  and takes a while; from then on, a few seconds.

## 0.21.0 (2026-12-08)

What is asked of a node, followed to the end: MeshCore requests in their
turn and waited for as the radio says, each button filling up until it is
on again, and what went unanswered said where it was asked.

### Nodes

- On MeshCore, while the radio logs in to a node or waits for its answer,
  the node's other buttons are off: the radio waits for one answer at a
  time, and would forget it for another. Something asked meanwhile, of
  another node or from another browser, says it is queued until its turn.
- The button pressed fills up as what it sent is waited for: on MeshCore,
  the login first, then the answer; on Meshtastic, the answer, then the
  pace the radio keeps, if it still does. It used to fill up with the
  pace alone, and stay off long after.
- A MeshCore request is waited for twice what the radio reckons it takes,
  as before, but five seconds at least rather than fifteen; a login and a
  ping too, which waited fifteen and ten.
- Under its heading, a section says its last request got no answer, how
  long ago for ten minutes, or why it was not asked, as its login failed;
  it no longer says nothing was asked yet.
- A login with the password kept, whose node did not answer or let it in,
  says so, rather than "with no password".
- Logging in from a node's Access section says whether it goes with a
  password, fills its button, and says why when it fails; it used to
  count down "with no password" and stay at 0 s.
- The guide tells how the buttons go.

### API

- A request waiting has `expires_at`, when it is given up on (migration
  0023); the sweep that gives up on requests goes by it, so a slow flood
  is no longer given up on before the radio expects its answer.
- `POST /radios/{radio}/requests` on a MeshCore radio answers once the
  radio is free and the request went.

### Fakes

- A MeshCore node set not to answer no longer tells its regions or its
  owner when asked anonymously.

## 0.20.0 (2026-12-08)

Radio links worked out with what each radio was given, kept for it; a
coverage as far as it is heard; and the map by keyboard.

### Radio links

- What a link and a coverage are worked out with is kept for each radio
  once changed, for the next time and every other browser. Each box shows
  faintly what is taken unless changed, and a button takes it back; the
  same values serve a line of sight and a coverage, A being the antenna
  and B the receiver.
- A coverage's radius, last of them, is as far as it is heard unless
  given: 72 radials are looked along first, out to 50 km, and the
  coverage goes to the farthest spot heard and a tenth more. A coverage
  kept says the radius it went to.
- An antenna is taken at 1 m, a radio in the hand, and 0 dBi, what a
  stock one does, net of what its cable loses; it was 2 m and 2 dBi.
- Each colour of the coverages' legends says the SNR it is, as the
  radios show it: the margin less what the spreading factor reads under
  the noise.
- The guide tells how it all works, in a section of its own.

### Map

- With a coverage alone on the map or both ends of a line of sight
  placed, the nodes and waypoints left out take no clicks, and their
  popups close.
- With the Tab key, the zoom's buttons first, then the map's menu, its
  legend, the map and its credits; the radio link's panel takes the
  focus as it opens and gives it back as it closes.
- The map, the zoom's buttons, the legend's and the clock's show they
  have the focus. The zoom's buttons are named in the interface's
  language.

### Interface

- Picking again the radio already picked no longer shows its old unread
  count for a moment.

### API

- `PUT /radios/{radio}/link-params`, and `link_params` on each radio:
  what its links are worked out with, where changed (migration 0022).
- `POST /coverage` takes no `radius_m` for as far as it is heard; the
  coverage kept has the radius it went to.
- A link end's gain is 0 dBi and a coverage's receiver 1 m high when not
  given.

## 0.19.0 (2026-12-07)

Radio links worked out on the map for any radio, line of sight and
coverage; MeshCore routes tried by hand; and a MeshCore radio's noise
floor, sensors and errors.

### Radio links

- In the map's menu, *Radio link* opens a panel docked at the map's right
  on a wider screen, the map narrowing beside it, and a sheet at its foot
  on a phone, folded down to its head when more map is needed.
- *Line of sight*: two ends, nodes or places tapped on the map, or *Use
  my radio*. The ground between them, the line, the first Fresnel zone
  and its tightest spot, with the values under the pointer; the distance
  and bearings, how clear the zone is (or how far the ground rises over
  the line), the Irregular Terrain Model's loss point to point against
  free space, the propagation mode, what reaches the far end against what
  the radio hears, and the SNR it is foreseen at. Where one end is the
  radio and the other a node it hears directly, the SNR it last heard it
  at is said under it. The map shows the link alone, coloured by how
  likely it is. A line of sight closed with an end placed is taken up
  again as it was.
- *Coverage*: where a radio is likely heard around an antenna, up to
  50 km, in three shades (marginal, likely, with room to spare), worked
  out on every core and kept. The coverages kept are listed, each with a
  switch to show it; one is deleted with a bin where the mouse hovers, or
  by sliding its row on a phone. Two switches, kept as preferences, take
  the nodes off the map while a coverage is shown (the panel closed too)
  and mark each antenna. The legend says the coverage's colours then.
  The panel opens on coverage.
- Heights, gains, frequency, power, spreading factor and bandwidth come
  from the radio's settings, and each can be changed.
- The ground's heights come from the Terrarium tiles, fetched as a place
  first needs them and kept on disk; `MESHCTL_TERRAIN_URL` gives another
  source of the same tiles. *Data* says how much room they take, and
  forgets them.
- It is a model of the ground alone: walls, trees and a node indoors are
  not in it, and real links fall short of it.

### MeshCore: routes by hand

- A route tried from the radio's own page: the node to reach, the
  repeaters to go through, and a trace along them, its answer below. A
  contact's route can be tried too, before saving it.
- The node to reach can be written by its hash, of 1, 2 or 3 bytes, when
  the radio does not know it.
- A route's repeaters picked on the map, one tap a hop, from the radio
  out; a hop shared by several nodes at the width asked offers them to
  choose from.

### MeshCore: the radio's state

- Its noise floor, charted live while unfolded, read every two seconds
  as the firmware measures it.
- Its own sensors in its status: its microcontroller's temperature and
  any sensor of its board.
- A node's telemetry charted from what it sends by itself; the radio's
  own is read every minute for its charts.
- Its error flags, and a repeater's or a room's, in words, one a line;
  they were a number in hex.

### MeshCore: the map by kind

- Its map and legend tell nodes by what they are instead of by hops:
  companions blue, repeaters violet, rooms magenta and sensors grey, rooms
  and sensors with icons of their own and as large as repeaters. Those
  heard directly are ringed in green, as on Meshtastic.

### Meshtastic

- Protobufs at ea05fa0: a battery's voltage curve (`PowerConfig.ocv`)
  goes with backups; the MAX31865 and SGP40 sensors.
- A channel's dialog scrolls between its heading and its buttons; it stood
  as tall as its fields, its buttons out of reach.

### Interface

- On a phone, the chats have a button to the radio's channels.
- On a phone, a dialog's buttons fill the row.
- A node's page is drawn again only where it changed, not with every
  packet heard; a MeshCore radio's status is asked for once.
- A channel's mark and a route suggestion sit in the middle of their
  card on a phone.

### API

- `GET /radios/{radio}/meshcore/air`: the radio's noise floor, last
  signal and airtime, light to ask often. A MeshCore radio's status tells
  its `sensors` and its error flags.
- A traceroute request may carry a route, the repeaters in order; one
  that is none or too long is a 400. To node 0, it goes to the route's
  last hop.
- `POST /link/profile`: the ground between two ends and the link over it.
- `GET` and `POST /coverage`, `PATCH` and `DELETE /coverage/{id}`,
  `GET /coverage/{id}/image` (migration 0021).
- `DELETE /storage/terrain`; storage tells the room the terrain takes.
- Preferences `coverage_sites_hidden` and `coverage_nodes_hidden`.

### Fake radios

- fake-meshcore answers `SEND_TELEMETRY_REQ`: its own telemetry at once,
  or a contact's over the air.
- Its `PATCH /radio` takes `errors`, the firmware's error flags, told in
  its core figures.

## 0.18.0 (2026-12-06)

MeshCore repeaters, rooms and sensors administered from the panel, every
setting of a MeshCore radio of your own, and backups of both meshes.

### MeshCore: administering a node

- A repeater, a room or a sensor you are logged in to as its admin is
  administered from its page, with the gear, as a Meshtastic node is: its
  name and place, what it says of its owner and how often it advertises;
  its radio; how it repeats (flood limits, loop detection); its passwords
  and whether it lets read-only logins in; power saving and GPS. All of it
  goes by its console, each answer matched to its command. A change to
  its radio does not reboot it: the page says it takes a reboot.
- Its actions: reboot, shut down, advertise (zero hop or to the whole
  mesh), set its clock, discover its neighbours, clear its figures.
- Its access list, edited: who gets in as what, added from the nodes your
  radio knows, or removed. It moved from the node's page to its admin
  menu, as only its admin is told it.
- Its regions, as a tree: open or closed to what floods in, which one its
  own adverts go in, and where it is. New, rename, move and remove, each
  in a dialog. A tree too long for one answer is read by parts.
- Its console, in its admin menu, each answer under the command it
  answers.
- The gear is off until you are logged in as its admin, and says why.
- Only tested against the fake MeshCore radio: feedback from real
  repeaters welcome.

### MeshCore: your own radio

- Every setting its console has, beside the companion protocol's: its
  transmit delays, listen before talk, interference threshold, AGC reset,
  boosted receive gain, GPS detail, its Bluetooth PIN and name where it
  has Bluetooth, its battery reading's multiplier. Reboot, shut down and
  factory reset among its actions. Its settings in four tabs, as on a
  phone.
- *Discover neighbours*, on its page, under *Advertise*: it asks the
  repeaters, the sensors or both that it hears straight who they are,
  zero hop, without going through the mesh. Each answers with how well
  you hear each other, even one whose advert never arrived: that one
  shows as unknown, by its id, and is added to the radio with one click,
  straight, its name and place coming with its advert. A repeater answers
  four times every two minutes at most, and never if hidden or not
  repeating. Firmware 1.19 or later.
- A companion's console: one that lets your radio, on firmware 1.19, runs
  its commands, from its page; and a fourth switch in *What it may ask
  for* lets a contact run commands on yours. Commands from contacts not
  let in are ignored.
- A node's page offers only what its firmware answers: a room its status
  and telemetry, a sensor its telemetry and kept readings; whom it hears,
  its regions and its owner are a repeater's alone. The words on what a
  guest is told, and what a read-only login adds, are as the firmware has
  them.

### Backups

- A radio, Meshtastic or MeshCore, backed up to a file and put back from
  one, showing what would change first. Meshtastic's in the official
  `.cfg` profile its apps and CLI read; MeshCore's in a JSON of its own,
  with its private key when its firmware lets it out, its settings, its
  channels and its favourite contacts.
- Copies kept by meshctl too, by hand or on a schedule (daily or weekly,
  off by default), the oldest pruned. They carry keys and Wi-Fi and MQTT
  passwords: kept readable by meshctl alone, and gone with their radio.
- Putting back a copy of another node's identity is a choice of its own.

### Interface

- The node list's search box says how many nodes the filter chosen shows,
  on a phone too, where nothing said it.
- A section of a node's page refused (as when not logged in as needed) is
  asked once, not again and again.

### API

- Backups: `GET /radios/{radio}/backup`, `POST .../backup/preview` and
  `.../backup/restore`; kept ones under `/radios/{radio}/backups`, with
  `PUT .../backups/schedule`.
- A MeshCore node's settings and actions go through the same
  `/radios/{radio}/nodes/{node}/settings` and `.../actions` as a
  Meshtastic node's; `POST .../console` answers with the reply to the
  command.
- `PUT` and `DELETE /radios/{radio}/nodes/{node}/access-list/{member}`;
  `GET` and `PUT /radios/{radio}/nodes/{node}/regions`.
- `POST /radios/{radio}/discover` sends a discovery; its answers come as
  `discovered` events. `POST /radios/{radio}/nodes/{node}/keep` adds one
  that answered and never advertised.
- Asking a MeshCore node for what its firmware never answers is refused
  with 422 `unsupported_kind`.

### Fake radios

- fake-meshcore keeps a node's settings, access list and regions as its
  console changes them, answering with the prefix the firmware says back;
  it lets its private key out and in, and has a Bluetooth PIN.
- It answers discoveries: its contacts heard straight, and two repeaters
  and a sensor that never advertised.
- Its nodes answer as their firmware does: a room or a sensor no longer
  answers what only a repeater does, and a read-only login is told a
  node's sensors.

## 0.17.2 (2026-12-06)

- The map opened from the small map of a route traced to a node, on its
  page, shows the route at once, instead of flying to it from the whole
  world.
- A MeshCore channel's hints, as it is added or changed, say by
  themselves what a # in front of its name does: its key comes from the
  name, so knowing the name is enough to join.

## 0.17.1 (2026-12-05)

- A Meshtastic node asked for its position with none to give, as with no
  fix or sharing it on no channel, answers that nobody answered
  (`NO_RESPONSE`), as its firmware does. Its page showed nothing new; now
  its position section says it did not give it, and why it may be.
- The fake Meshtastic radio does the same with a node nowhere or at 0, 0,
  instead of making up a position near A Coruña.

## 0.17.0 (2026-12-05)

MeshCore's telemetry: repeaters and sensors that send it by themselves,
and companions that tell theirs to whom they let.

### MeshCore

- A repeater or a sensor on firmware 1.19 sends its telemetry by itself
  when it changes enough: on its page, *Send it by itself*, with how much
  its voltage or temperature has to change. meshctl asks for it again
  every hour and each time the radio connects. The repeater needs a
  read-only or admin login, and a region of its own; the page says when
  either is missing, or when it does not answer. What it sends is kept
  among its requests, marked as sent by itself. Only tested against the
  fake MeshCore radio: feedback from real repeaters welcome.
- A companion is asked for its telemetry from its page, with no login.
  It answers with what it shares with your radio, or not at all.
- *What it may ask for*, on a companion's page: whether that contact may
  ask your radio for its telemetry, its position and its sensors, as far
  as your radio's MeshCore settings share them with contacts allowed to.
  Also only tested against the fake.
- A node's position comes from its telemetry too, asked for or sent by
  itself, when it carries its GPS; one with no fix moves nothing.
- Removing a channel asks, as on Meshtastic, whether its messages are
  kept aside, back if the very same channel (name and key) is added
  again, or deleted. It says its slot is left free, the others where
  they are.
- A node's kind reads by its name alone: Companion, not Companion (CHAT).
  On a phone the node list shows it again, after how the node is heard.
- *Guest* in a node's access reads *Guest or read-only*.

### Nodes

- A favourite, or a node ignored, can no longer be removed, which lost its
  mark and brought an ignored node back as soon as it was heard; its
  drawer says which mark to take off first. A mark comes off a node the
  radio no longer has, so none is left that can't be removed.
- Removing many nodes at once offers all of them first (favourites and
  ignored left out), then 24 h to 30 d, 14 d picked to begin with.
- The switches on a node's page sit on the right, as in the settings.

### API

- `GET`, `PUT` and `DELETE /radios/{radio}/nodes/{node}/telemetry-watch`
  follow a MeshCore repeater's telemetry, told as `telemetry_watch`
  events; requests say `pushed` when the node sent them by itself.
- `GET` and `PUT /radios/{radio}/nodes/{node}/telemetry-access`: what a
  MeshCore contact may ask the radio for.
- `DELETE /radios/{radio}/meshcore/channels/{index}` takes
  `history=keep|forget`, keep when not said.
- Removing a favourite or ignored node is refused with 409 `node_marked`.

### Fake radios

Both fakes changed what they start with and how some nodes look: tests and
scenarios counting on the old ones need to say so in their files.

- Both start as factory radios. fake-meshtastic: NarrowFast, its primary
  channel alone, Wi-Fi off, MQTT off with the firmware's defaults (no more
  Lab channel or lab Wi-Fi). fake-meshcore: Public alone. Scenario files
  take `[[channel]]`; `lab` brings Iberia, Galicia, ACoruña, Lugo, Ourense
  and Pontevedra (as `#` names on MeshCore).
- fake-meshcore's made-up keys look like real ones: contacts without an
  `id`, the crowd's and adverts' keys no longer start with `ee`, `cc` or
  `ad`. It says it runs v1.19.0, and its console answers as firmware
  1.19's companion on a Heltec V4 does, settings included.
- fake-meshtastic reboots 7 s after a change the firmware reboots for,
  dropping its clients for a while; `PATCH /radio {"reboots": false}`
  keeps the link. Node list and factory resets do what they say.
- Both reboot and power off as radios do (`reboot`, `power off|on`), and
  `--stable` keeps the same radio each start.
- fake-meshcore: repeaters with `read_only_password` and telemetry
  subscriptions; companions that share telemetry, `shares_telemetry`;
  every packet heard logged, as the firmware does; messages heard straight
  from their sender (`via=`, `advert direct`). Its Wi-Fi settings are
  joined only on reboot.
- fake-meshtastic: favourite and ignored nodes in files and the API,
  texts from nodes not known and typed on the radio itself (`as me`),
  traceroutes the radio asks for, one relay per hop in them, its own
  telemetry by its id, and a packet taken done even if its client left.
- Command lines take backslash escapes (`\a`, `\n`, `\xHH`, `\u{HHHH}`).

## 0.16.3 (2026-12-04)

- A Meshtastic channel message no longer goes from one check to two and
  then to nobody heard it. A radio with MQTT hears its own message back
  from the broker and says someone got it, then goes on trying on the air
  and gives up if no radio passes it on. Now only a radio passing it on
  makes it two checks. One got through MQTT says so in its details and in
  its mark's words, and the API tells it as `via_mqtt`, also on
  `message_status` events.
- The fake Meshtastic radio answers its own packet back from its MQTT
  broker as the firmware does, and a text to a channel can go unrelayed,
  with `radio channel_relayed=false`: after its tries it says nobody
  answered.

## 0.16.2 (2026-12-04)

- On Windows, a radio by Bluetooth no longer reconnects over and over: the
  link closed as soon as it opened. Windows is also asked to keep it while
  in use.
- On Windows, a radio on USB with USB of its own (nRF52, ESP32-S3) is told
  someone is at the other end, as Linux and browsers do, so it speaks.
- On Windows, with `RUST_LOG` set, the app writes what it does to
  `meshctl.log`, beside what it keeps, the one before kept as
  `meshctl.old.log`.
- The container is based on Alpine 3.25.

## 0.16.1 (2026-12-04)

- A node that says it is near 0, 0, as one with no fix or set up wrong
  does once its channel rounds it, is left off the map: its page shows the
  coordinates with a warning that they are likely wrong. The API gives
  them as `doubtful_position`, its `position` none.

## 0.16.0 (2026-12-03)

MeshCore's direct messages tried again until they arrive, and routes found
kept by the radio.

### MeshCore

- A direct message not acknowledged goes again, up to three times along
  the path the radio keeps; then, the path forgotten, flooded up to twice,
  as MeshCore's own app does, the flood's acknowledgement bringing a new
  path. An acknowledgement of any try delivers it.
- Each try waits a little more than the radio reckons it takes before the
  next, as MeshCore's Python library does; only the last waits twice as
  long, five seconds at least.
- A route search's answer is taken by the radio when it keeps no path to
  the node; a path it keeps, learnt or given, it goes on with.
- The route card says when the route shown was found, and whether the
  radio keeps it, beside it rather than in its header; one the radio does
  not keep it offers to use.

### MQTT through meshctl

- A radio's MQTT goes through lora-mqtt, the MQTT client made for
  Meshview, in place of meshctl's own: the same MQTT 3.1.1 and the same
  TLS, the broker reached at whichever of its addresses answers first,
  IPv6 before IPv4, and a subscription the broker refuses told in the log.

### Fixes

- A node that does not answer the guest login made before a request was
  said to have not let the radio in. It only did not answer: it may be
  far, the answer may have been lost, or it may want a guest password.

### API

- A route request (`route`) on MeshCore leaves the route found on a radio
  that keeps none to the node.

### Fake radios

- The fake MeshCore radio says when a direct message floods, its contact
  having no path, as the firmware does.
- The fake Meshtastic radio's own MQTT goes through lora-mqtt too.

### Website

- Its screenshots in Galician and Portuguese, the panel in those
  languages.

### Under the hood

- rustls 0.23.48, which deprecates its ring provider: meshctl keeps ring
  on purpose, with why, and what to change should rustls drop it, written
  beside its uses.

## 0.15.0 (2026-12-03)

A Meshtastic radio's own log in the panel, by the network, by cable or by
Bluetooth, a MeshCore radio's Wi-Fi, and meshctl in Portuguese.

### A radio's log

- What a Meshtastic radio's firmware tells of what it does, as it does it,
  for finding out what is wrong with it: in its settings, under Device →
  Log, turned on with a switch. meshctl keeps its last 5000 lines, in
  memory only.
- Over the network, by syslog: meshctl sets the radio's syslog server to
  itself, keeps the one it had and passes on to it what comes, and puts it
  back once turned off. The radio starts again for it, and the panel says
  so before. meshctl listens on UDP only while some radio sends it its log.
- The port: one given, in `MESHCTL_SYSLOG_PORT`, is kept to; while
  something else has it, the panel says so, and meshctl tries again, later
  each time, or at once when asked from the panel. None given, it takes the
  one the radios were told, else 5514, else any free, and sets anew the
  radios still sending where it was before. Behind a NAT,
  `MESHCTL_SYSLOG_HOST` is the address the radio reaches, `host:port`. The
  container's image gives 5514 and exposes it.
- By serial or USB, and by Bluetooth in the apps: the radio's debug logs
  on, for the link only, with no restart, and set again each time it comes
  back; nothing is left changed on it.
- A plugged radio's console is read too until meshctl speaks to it, so
  what it says as it starts is in its log: a radio started again, as a
  board whose USB is a bridge does without closing its port, is read again
  at once, and one dropping off its port is looked for again every quarter
  of a second for a while.
- A radio set otherwise since, as by another app, reads as off, and meshctl
  forgets it two minutes later, leaving it as it is.
- Each line in its level's colour, warnings and errors on a tint of
  theirs, and each part of the firmware that speaks in a colour of its
  own. Filtered by level and by words, paused, downloaded, and enlarged to
  the whole page, to read it as it comes.

### MeshCore

- A companion built with Wi-Fi, which takes apps by TCP on port 5000, has
  a tab of its own in its settings: whether it uses the Wi-Fi, the network
  and its password, and whether it is connected now. A radio without it
  says so.

### Portuguese

- meshctl speaks Portugal's Portuguese beside English, Spanish and
  Galician: the panel, its settings and the radios' codes, the export of a
  node, the notifications on the desktop and on Android, the command line,
  and the Flatpak's metadata; emojis searched by their Portuguese names. A
  browser or system in Brazil's Portuguese gets it too.
- It is a first draft, by someone who does not speak it: corrections from
  those who do are most welcome.

### Translations

- Every text meshctl shows is now in `locales/`, a folder per catalog and
  a JSON file per language, and its README says how to correct a text or
  add a language.
- Each translation keeps a print of the English it was checked against:
  the tests tell which ones were left behind by a change to English.
- The README of a node's export is laid out by meshctl, its files' names
  in a column, whatever the language's words; translations no longer keep
  its spaces by hand.
- The website, <https://meshctl.ogarcia.me>, is made from templates and a
  catalog of its own, as the rest, and is in Galician and Portuguese too;
  its language is chosen from a menu.

### Fixes

- The bell that ends the firmware's canned messages, a character no
  browser shows, reads as 🔔 in its bubble, its quotes, its details and
  its notifications, as the apps show it. Kept as it came.
- Two changes to a radio's settings at once, as its role and its device's
  section, could undo each other; to another node, over the mesh, even
  minutes apart. Each change now waits for the one before.
- Saving a MeshCore radio's settings put back what had changed on it
  meanwhile, as where meshctl told it it is: what was not edited now goes
  as the radio has it.
- A MeshCore radio's settings page lost what was being edited whenever the
  radio said anything, as its battery.

### API

- `GET` and `PUT /radios/{radio}/log` read a Meshtastic radio's log and
  turn it on or off; each line comes as a `radio_log` message on the
  events. A syslog port given and taken answers `syslog_port_busy` (409),
  and the log's `port_busy` tells it.
- `GET` and `PUT /radios/{radio}/meshcore/wifi`, and
  `.../wifi/password`, a MeshCore radio's Wi-Fi.
- The preferences' `language` takes `pt`, and a node's export `lang=pt`.

### Fake radios

- The fake Meshtastic radio sends what it says by syslog, to the server
  its network settings give, and to its clients as the firmware's serial
  console does, with its debug logs on.
- The fake MeshCore radio has Wi-Fi, or none (`wifi`, a knob of its API
  and a field of `[fake]`), and answers its console's Wi-Fi commands as
  firmware 1.18.0 does.

### Under the hood

- Tauri 2.13, `windows-rs` 0.101 and Kotlin 2.5.

## 0.14.0 (2026-12-02)

A command line for the daemon, meshctl in Galician, a MeshCore node's route
given by hand, pings to any repeater, room or sensor, and texts as long as a
MeshCore radio sends.

### Galician

- meshctl speaks Galician beside English and Spanish: the panel, its
  settings, the export of a node, the notifications on the desktop and on
  Android, and the command line's help. Chosen in the preferences, or
  taken from a browser or system in Galician.
- It is a first draft: corrections from those who speak it are welcome.

### The command line

- `meshctl`, beside the daemon in the releases and in the image, asks it
  what the panel shows, through the same API: the radios, their
  conversations and nodes, a chat's last messages, a message sent and
  waited for, every message as it comes, and a route traced.
- A radio by its number in `radios` or a part of its name; a channel by its
  slot or name, a node by its id or name. What only reads, with no radio
  said, looks in every one.
- The daemon found by `--url`, `MESHCTL_URL` or `~/.config/meshctl/cli.toml`,
  its token the daemon's own `MESHCTL_TOKEN`. In colour on a terminal,
  `--json` for programs, its help in English or Spanish.

### MeshCore

- A node's route can be given by hand: direct, or hop by hop, each picked
  from the repeaters and rooms heard or written as its hash, of 1, 2 or 3
  bytes, and dragged into order. Its page says through which it goes.
- A ping goes to any repeater, room or sensor, whatever its route, with
  the whole of its key's hash where the radio takes it; a room or a sensor
  answers only if set to forward packets, and its page says so.
- A message is as long as the radio sends it: 160 bytes, less the sender's
  name on a channel, where the firmware puts it before the text and cuts
  the rest without a word. The composer counts to it, the daemon refuses
  what goes past it, and automatic replies are cut to it.

### Meshtastic

- The firmware's newest protobufs: the display's radar view, which a
  section saved from meshctl set back to off, three boards more by name,
  and the LoRa front end's automatic mode.

### Fixes

- Moving a channel while the last move was still on its way to the radio,
  as two quick moves do, could leave a channel twice and lose another, on
  MeshCore and on Meshtastic alike. Moves now go one after another, each
  from the slots as the last one left them, and the panel waits for one
  before taking the next.
- On a phone, holding a message no longer starts a selection that "select
  all" takes to the whole panel; messages are copied from their menu.

### API

- `PUT /radios/{radio}/nodes/{node}/route` sets a MeshCore node's route; a
  node's `route` tells it, its hash size and hops.
- A message's text past what the radio sends answers `invalid_message`.
- The preferences' `language` takes `gl`, and a node's export `lang=gl`.
- Reordering a MeshCore radio's channels reads its slots first: an order
  that is not of every channel it has, each once, answers
  `invalid_settings`.

## 0.13.0 (2026-12-01)

A radio's MQTT through meshctl, nodes ignored and muted, a preview of the
pages linked in messages, and fake radios that read a real broker.

### MQTT through meshctl

- A Meshtastic radio with its MQTT module set to go through its client
  never reaches its broker itself, and meshctl did nothing with what it
  handed over, so the setting did nothing. Now meshctl links the radio to
  the broker its module names, subscribes as the firmware would, and
  passes messages both ways: on Android, the desktop apps and meshctld
  alike. The radio's page shows how that link goes, and why it failed.
- The firmware takes any certificate from its broker over TLS; meshctl
  checks it as a browser does, unless the radio's editor says otherwise,
  for a broker of one's own with a certificate signed by itself. A broker
  refused for its certificate says so on the radio's page, and where to
  change it.

### Nodes

- A node can be ignored: a Meshtastic radio drops what it sends; on
  MeshCore, whose radios know of no such thing, meshctl leaves its
  messages out, direct or in a channel.
- A node can be muted: a Meshtastic radio stays silent as it writes.
- On Meshtastic one mark goes first, as the apps keep them: a favourite is
  not ignored, nor one ignored a favourite or muted, until the mark it has
  is taken off; the panel says why.
- Beside a node's name, its marks: favourite, muted, ignored; what is done
  with them, among the actions of its page. Neither a favourite nor one
  ignored is swept or pruned as old.

### Messages

- Web addresses in a message open in a new tab, without the punctuation
  that ends the sentence after them.
- Under a message, a preview of the first page it links that says
  something of itself: its title, description and image. The daemon asks
  for it, never on a private or local address, and keeps it a week; the
  browser speaks to no other site. On by default, off from the
  preferences.
- In the menu to share in a conversation, the radio's place is crossed out
  where it cannot be sent, saying why.

### Fixes

- Switching radios on the desktop no longer flashes an unread count on the
  radio left.

### API

- `GET /link-preview` gives a page's preview; `no_link_previews` in the
  preferences turns them off.
- A node's `ignored` and `muted`, set with
  `PUT /radios/{radio}/nodes/{node}/ignored` and `…/muted`; a mark held
  back by another answers `node_marked`.
- A radio's `mqtt_verify`, set with `PUT /radios/{radio}/mqtt-verify`; its
  status's `mqtt_proxy`, and the event stream's `mqtt_proxy`, tell how its
  link to the broker goes.

### Fake radios

- They start empty; what they had before is the `lab` scenario, and
  `reset` empties them again.
- They are named and numbered after a ship of Iain M. Banks' Culture,
  unless their file or `[fake] random` says otherwise; ships also go among
  a crowd.
- A MeshCore contact's path can be given by its hops.
- A fake Meshtastic radio reads a real MQTT broker as the firmware's
  downlink does, dropping what the firmware drops, and, only if told
  through its API or panel and only to the broker named in
  `[fake] mqtt_uplink`, publishes its clients' texts; with
  `proxy_to_client_enabled`, it goes through its client instead.
- Its node list holds as many nodes as its board's does in the firmware,
  or as `[fake] max_nodes` says, making room as the firmware does.
- Forms keep their boxes in line.

## 0.12.0 (2026-11-30)

One line of messages for each radio, what the radio itself says shown, a
node's page exported, a radio's battery set as it is, and the fake radios
released, ready for the splitters' tests.

### Sending

- Every message a radio sends, whoever writes it (the panel open in
  several places, a reaction, an automatic reply), waits its turn in one
  line, marked with the clock meanwhile: a Meshtastic radio's at least
  2.2 s apart, as its firmware drops a text sent within 2 s of the last; a
  MeshCore radio's in turn. One refused as too soon, as when another of its
  clients sent just before, goes once more; one left waiting when meshctl
  stops fails as not sent.
- A Meshtastic radio with its queue to the air full drops what it has no
  room for, saying so only in its queue status, which meshctl did not read:
  such a message stayed as sending for good. Now the line hands nothing
  over while the radio has no room, waits for it to say it has, and sends
  again one it dropped; after three tries it fails, saying its queue stayed
  full.

### What the radio says

- What a Meshtastic radio tells of its own shows over the panel: its duty
  cycle spent, in amber, counting down the minutes until it can send again
  and gone then; a traceroute too soon, or to everyone over more than one
  hop, in the panel's words; any other in the firmware's.

### Battery

- A radio's battery settings are together, last in its form: what it shows
  (its level and a plug when plugged in, its level only, or nothing);
  whether it is plugged in, as the radio says, always on its battery
  (MeshCore) or always plugged in, now for Meshtastic too, for boards that
  cannot measure theirs; and, on MeshCore, its battery type, Li-ion or LiPo,
  or LiFePO4.
- Plugged in, a radio shows a plug where it showed nothing.
- A MeshCore radio's level is read from its voltage as Meshtastic's
  firmware reads a resting cell, by its battery type, rather than in a
  straight line.

### Export and saving

- A node's page exports what it shows over the while its charts show, as a
  ZIP: the node as JSON, its telemetry, what it was asked and its
  traceroutes as CSV, and a README in the interface's language.
- The Android app and the Flatpak ask where to save a file, with the
  system's own Save as, where before nothing was saved.

### Fixes

- Switching radios no longer flashes the empty map notice, nor takes every
  node off the map while the new radio's are read.
- The map stays where it is as the window changes size, as when a browser
  shows or hides its bookmarks bar.
- An unanswered route on the map goes away by itself after a while.
- The top bar's menus open over the page, not under it.
- A chat's day lines no longer cut a conversation short.
- The failed message mark no longer turns the cursor into help.
- The desktop apps' notifications are said in the interface's language, in
  the panel's own words.

### API

- A radio's battery settings are `battery` in a radio, kept with
  `PUT /radios/{radio}/battery`, which replaces `PUT /radios/{radio}/power`.
- `GET /radios/{radio}/nodes/{node}/export` gives a node's ZIP.
- The event stream carries `radio_notice`, what a radio tells of its own.

### Fake radios

- Released for the first time, as static binaries for Linux, with a page
  of their own on the website: a fake Meshtastic radio and a fake MeshCore
  companion, each with a panel and an API, scenarios, commands and crowds.
- They play their firmware as the splitters' integration tests need it:
  queue status, special nonces, one client at a time, firmware 2.8's slim
  node list and replay, pacing, duty cycle, a full queue, missing channels,
  contacts kept byte for byte and listed one at a time; and what they hear,
  they learn.
- Their events can be waited on and read by a test, by kind, with what went
  over the wire; they start on any free port, saying where once ready; and
  knobs let a test provoke what it needs: paces, telemetry as given, seeded
  nodes, held answers.

## 0.11.2 (2026-11-29)

- An automatic reply that reacts and answers sends its text 5 s after its
  reaction: sent right behind it, the text was lost through a relay still
  repeating the reaction ([#4](https://github.com/ogarcia/meshctl/issues/4)).

## 0.11.1 (2026-11-28)

- On a phone, the notifications' sample without the text is as wide as the
  one with it.
- On a phone, *Clean now* in the data settings stays beside its words,
  which take two lines, rather than going down to a row of its own.

## 0.11.0 (2026-11-28)

The phone's location for radios, a remote node's settings asked a screen
at a time, and routes traced before on a map.

### Location

- On Android, a radio can take the phone's position as its own, with the
  app closed too while it keeps listening: *Share the phone's location*,
  in its editor, asking leave for the location as it is turned on.
- It is told only as the phone moves. A Meshtastic radio gets a position
  every 25 m, no more than once every 30 s, and again on each sync; a
  MeshCore one has its advert position set every 100 m, no more than once
  every 5 minutes. Standing still, nothing; a fix less precise than 100 m
  is ignored. A Meshtastic radio with a fixed position or its own GPS on
  keeps its own.

### Remote settings

- A remote Meshtastic node's settings open on a menu: user, channels,
  LoRa, device and the rest, each screen asking the node for its own part
  only, as the official app does, rather than all at once. Saving asks for
  no more than the change needs.
- Channels say how many of the eight are in while they come.

### Routes

- A node's page shows its traceroutes on a small map, a click on it opening
  the route on the big map; the ones before are picked from a list in the
  same drawer.
- A route there and back by the same way reads on a small map as one line
  with an arrow each way.
- A node's popup on the map, with a route already, has *Trace again*
  beside it: it only traces, the map stays where it is.
- A route opened from a small map is taken in whole on the big one, not
  zoomed in on its node.

### Going back

- The browser's back button does as the app's, once the panel is touched.
- On a wide screen, back goes to the page it came from, never to a
  phone's lists; from the map, back to the node's page it came from.
- A node's settings go back to their menu, then to its page.

### Fixes

- Copy buttons say they copied: their icon becomes a tick for a moment.
- Requests are given up on after a minute, not two; the official apps
  wait less still, but asking again sooner tends to flood the mesh.

## 0.10.0 (2026-11-28)

The live packets drawn as the rest of the panel, and each radio's battery.

### Live

- A packet opened shows what it says over its text, as the rest of the
  panel shows it: a text whole, with who wrote it on a MeshCore channel; a
  node's status; a position, a waypoint or a MeshCore advert on a small map,
  a rounded position with the circle of how far off it may be, a waypoint
  by its emoji; what more a position tells, its altitude, speed, heading,
  satellites and source, in boxes; a waypoint's emoji, name, description,
  expiry and lock, or that it deletes one for everyone.
- Telemetry as a node's figures: battery, channel use, airtime and time on;
  every sensor of its environment; each power channel; how the radio sees
  the mesh. Measures of other kinds by their names.
- Who a node info or an advert says sent it, by its avatar, with its id,
  model and role.
- A traceroute's ways there and back, hop by hop with how well each was
  heard, and on a small map; one on its way, as far as it went.
- The neighbours a node hears, as its page lists them.
- Whether what a routing packet answers got there, or why not, in words.
- A Store & Forward server's heartbeat, statistics and history, and what
  its clients ask.
- What a packet answers or replies to, when it is in the list, opens from
  it.
- On a phone, copying a packet takes the drawer's width.

### Battery

- A radio that runs on its battery shows how full it is, by an icon and in
  percent, beside its name in the sidebar's heading, on the phone's radio at
  the top and in its list of radios; in red under 20%. Plugged in, nothing.
- Meshtastic says it itself. MeshCore says only its voltage, when asked:
  meshctl asks as it gets in sync, then every ten minutes, every two once
  low, and reads it in a straight line from 3.0 V to 4.2 V, as the MeshCore
  apps do; at 4.2 V or more it is taken as plugged in.
- A MeshCore radio's *Power*, in its editor: as its battery says, on its
  battery, always shown, or plugged in, never; for boards that read on USB
  a voltage a battery might.

### Fixes

- A conversation opened with what was not read leaves the line where it
  starts in sight, under some of what was read before, rather than under
  the way back to the newest, which hid it.
- A route on a vector map stays together as the map zooms, its way there
  and back a few pixels apart at any zoom, and no longer blinks as the mesh
  tells of its nodes.
- The live packets' words follow the language.

### Documentation

- How a new language goes into the tables of names kept in the code, in
  `names.rs` and the README.
- The guide tells the live packets' drawer, the battery and *Power*.

### Development

- The fake Meshtastic radio's repeater can be heard as a Store & Forward
  router; the fake MeshCore radio's battery set to a voltage.

### Under the hood

- The Android app built with Gradle 9.9.3, and the Windows app with
  `windows-registry` 0.100.

## 0.9.1 (2026-11-27)

- Leaving a page before what it asked for came, as a node's settings read
  over the mesh, which takes a while, no longer hangs the interface until
  it is reloaded.

## 0.9.0 (2026-11-27)

Nodes removed many at once, MeshCore radios full and their favourites, and
more of a node administered over the mesh.

### Nodes

- A third way to remove a node, beside out of the radio and everything:
  *Only from meshctl*, which deletes all meshctl kept of it, as everything
  does, but asks the radio to forget nothing, and reads it again from it as
  it has it. For whatever meshctl kept of a node that is wrong or no longer
  wanted.
- A bin in the list of nodes' heading removes many at once, rather than
  waiting for meshctl to clean up on its own: of those the list shows, as
  searched and filtered, the ones not heard for more than 8 hours, a day,
  3 days, a week or a month, never a favourite; each of the three ways, with
  how many it takes. It goes one node after another, as far as it got
  shown, and stops at will.

### MeshCore

- A full radio, which keeps no more of the nodes it hears, is told of over
  the panel and as a notification, by the app meshctl runs within or the
  browser: once an hour at most, with the way to the settings that let the
  oldest go. A contact it let go to make room for another is no longer on
  the radio here, still known.
- Favourites: the star on a contact's page marks it on the radio, as the
  firmware keeps it, the rest of its flags as they are. A full radio
  allowed to overwrite one never lets a favourite go.
- A contact with no route says how far its latest advert came from, the
  fewest hops of its copies: "No route · advert 2 hops away" on the list of
  nodes and in chats, on the map's hover and popup, and in its pin's colour.
  Never used as a way to it, which the radio learns otherwise.

### Administering a node

- A node's status message, asked of it apart from the rest of its settings
  and changed as the radio's own: one whose firmware has none, which may not
  answer at all, holds the rest up no longer.
- *Nodes*, under *Device*: what the node does with the nodes of its own
  list, not the radio's. One the radio knows, or a contact's link, sent as a
  contact and a favourite (on a Client Base, made one apart once it has the
  contact); or no longer a favourite, ignored or no longer, forgotten. The
  node does not let its list be read: what it has is not shown, only
  whether it acknowledges each change. Never a contact with no key to trust.

### Fixes

- The zoom's buttons on a dark map stay dark once pressed, and dimmed, not
  light grey, as far in or out as the map goes.
- A trace or a request with no answer no longer says none came in two
  minutes: one to a MeshCore node is given up on in seconds.
- Menus no longer close by themselves: a node's, as the node is heard; a
  chat's share menu and a MeshCore channel's region menu, as messages come
  to another radio.
- A MeshCore room's, repeater's or sensor's page no longer crashes a debug
  build of the interface.

### Documentation

- coresplitter named beside tasticsplitter, for MeshCore, wherever sharing
  a radio between clients is told.
- The guide tells each of the above.

### Development

- The fake radios are a crate of their own, `meshctl-fakes`, with a README:
  `fake-meshtastic` and `fake-meshcore`, each in modules. New scenarios: a
  crowd of nodes on either, a MeshCore radio full with adverts of every
  kind, MeshCore favourites, and a Meshtastic neighbour with an old firmware
  or a list of nodes of its own.

## 0.8.0 (2026-11-27)

Meshtastic's waypoints, with their fences, and vector maps.

### Waypoints

- Meshtastic's waypoints, as the official apps and the firmware share them,
  heard on the mesh and kept for each radio: on its map as their emoji, and
  in a popup that tells who shared and changed them, when they expire and
  on which channel.
- Shared from the map's own menu, a right click or a long touch: an emoji,
  a name and a description, a date to expire on, the channel to go on, and
  how many hops, from 1 to as many as the radio's settings say. Locked to
  the radio, or open for anyone to change. Changed and deleted for everyone
  where the radio may, as Android's app allows; or forgotten here alone.
- A waypoint only in meshctl, never sent, on any radio, MeshCore's too: to
  see on the map, and to share later if wanted.
- Fences: a circle of 100 m to 5 km around a waypoint, or a box, the area
  the map shows. Its author says whether a node going in or out is told
  of, of the favourites only maybe. meshctl watches the radio's own fences,
  and another's once asked from its popup: the latest crossings are kept
  and shown there, and told over the panel and as notifications.
- New waypoints shared by others are told of as notifications too, as each
  channel's notifications say.
- A pin shows or hides the waypoints on the map, for each radio.
- Nodes and waypoints on the same spot open together in one list.

### Maps

- Vector maps, OpenFreeMap's, sharp at any zoom, picked in *Appearance*
  beside OpenStreetMap's tiles, which are still the default. They come
  detailed, vivid, or plain in greys, each with a dark version of its own.
  The small maps on a node's page and in chats stay as tiles.
- OpenStreetMap's tiles may be black and white, for the nodes to stand out.
- A browser that cannot draw vector maps, with no WebGL 2, shows the tiles
  instead and says so, with a way to make it for good; the setting kept for
  every other browser stays as it is.
- The clock and the waypoints' pin are behind three dots under the zoom's
  buttons, in the accent while either leaves something out.
- A popup opened by the map's buttons, its legend or a notice moves the map
  to be clear of them.
- *Appearance* has the map's settings together: its theme, its type and
  its colours.

### Interface

- meshctl's icon, in the browser's tab and in notifications, is in the
  panel's accent.
- The API reference, at `/api/docs`, in meshctl's colours under a bar of
  its own, with the way back to the panel, the guide, the website and the
  code, and an icon of its own in a deep red.

### Fixes

- The panel no longer flashes in amber, or in the system's theme, while it
  loads in another accent or theme.
- A Meshtastic node that reads no messages has its chat button greyed out
  on the map's popup too, as on its page.
- MeshCore repeaters and sensors, which drop any text they are sent, are no
  longer offered a chat.

### Documentation

- A guide to using meshctl, on the website, in English and Spanish.

## 0.7.0 (2026-11-26)

Each node in a colour of its own.

### Nodes and chat

- A node's avatar, on the list of nodes, in chats and on its page, is no
  longer coloured by how many hops away it is, but as Meshtastic's apps
  colour it: by its number, kept within a lightness and chroma that read
  well on the light theme and on the dark. A MeshCore contact is coloured
  by its whole name, the same in chats as on the list, so that call signs
  that start alike do not look alike.
- In a chat, who speaks is in that colour too: their name over their
  messages, and a quote of theirs, made dark or light enough to read on the
  bubble. What the radio itself sent, quoted, stays in the accent.
- The map still colours its nodes by how many hops away they are.

### Fixes

- The map's buttons, on a node's popup, no longer warn in the browser's
  console when used.

## 0.6.0 (2026-11-26)

Other Meshtastic nodes administered over the mesh.

### Remote administration

- *Administer*, on a Meshtastic node's page, opens the same settings page
  as the radio's, for the node: its owner and role, its LoRa, its channels,
  every section of its configuration and modules, read from it over the mesh
  and changed on it, sealed to its key. Each section is asked for as it is
  opened, and what the node took is read back.
- Every change asks first; those to its LoRa and its channels say they may
  leave it out of reach. What is on its way says so and holds still; a node
  that does not answer, or does not take the radio's key, says so, with the
  radio's key to give its owner.
- Its fixed position, set as the radio's is, from where it was last heard.
- Reboot, shut down, forget its nodes, or go back to its factory settings:
  for a node administered, and for the radio itself, among its settings'
  sections, as *Actions*.
- The radio's own admin keys, up to three, added from the nodes known or
  written, under *Device*, *Security*.

### Chat

- A trash can in every chat: a channel is emptied, and so is a MeshCore
  room, both staying on the radio; a conversation with a node is deleted.
  Each asked first, and only in meshctl, not on the mesh.

### Map

- A clock under the zoom's buttons picks how long ago a radio's nodes have
  to have been heard to be on its map: all, or within 8 hours, a day, 3
  days, a week or a month. Kept for each radio; the radio's own node is
  always there.

### Fixes

- Adding a radio changes nothing on it: the channels it has silenced are
  taken as meshctl's, rather than undone.
- A heading's menu, on a phone, as wide as its items, and not pushed right.

### Documentation

- What a message's marks say, and how to administer a node, in the README.

## 0.5.0 (2026-11-26)

Sharing in chats, conversations silenced, and where a radio is.

### Chat

- A "+" beside what is written, to share a contact, a channel or a place.
  On MeshCore as its apps write them: a contact as its key, kind and name,
  a channel by its `meshcore://` link, a place as `latitude,longitude`, any
  picked on a map. On Meshtastic, contacts and channels by their links, and
  where the radio is as its position packet, as precisely as the channel
  shares it.
- What is shared shown as what it is: a contact to see or to add to the
  radio, a channel, with its padlock, to see or to add, a place on a small
  map that opens the big one. On Meshtastic, a place written by hand too.
- A conversation silenced from its heading, for good: no notifications,
  its unread count quiet, a crossed bell beside its name. On a Meshtastic
  channel it is the radio's own silence too, set as meshctl has it.
- While the radio is off, what a message is written in says so itself.

### Radios

- Where a radio is, picked on a map, written, or taken from the device
  meshctl runs on: Meshtastic's fixed position, MeshCore's advertised one.
- A MeshCore radio's GPS on or off, where it has one.
- MeshCore's nodes heard but not added by the radio listed apart, and added
  from their row, their page or their chat; those with no route listed too,
  and the filter through repeaters said as it is.
- The MQTT map's precision on a slider, within what the firmware takes.

### The apps

- On Linux and Windows, radios by Bluetooth, as on Android, paired by the
  system first. Not yet tried on a radio: tell how it goes.
- On Android, the system's back goes back, and twice to leave; where the
  phone is asked for only when a radio's position is taken from it.

### Fixes

- A module's switch is seen to flip as it shows after another.
- No companion's note on the radio's own node.

## 0.4.0 (2026-11-25)

Notifications of the messages heard, wherever meshctl runs.

### Notifications

- Of the messages heard where you say: each radio's direct conversations,
  one node's, or a channel, followed wherever it goes on the radio,
  everything said there or only when it mentions the radio, as `@Name` or
  `@[Name]`.
- Never of the radio's own, a reaction, what comes as it catches up or long
  ago, nor of the conversation you have in front of you.
- A page of their own among meshctl's settings: on or off, with the text or
  only who wrote and where, as two samples show; each radio folded, none,
  some or all of it at once.
- In the browser, while the panel is open in a tab, if it lets; on Android
  and on Linux's desktop, by the app, with its window closed too: one for
  each conversation, which opens on it, and goes once it is read. On
  Windows, as best it can.
- Off on their own, on within the apps, for the direct messages.

### The apps

- On Linux and Windows, going on with the window closed is a setting too,
  as on Android: off, closing it quits meshctl.
- The Android app built with Gradle 9.9 and Java 25.

### Under the hood

- Every dependency brought up to date, the cryptography's new generation
  among them, checked against what the firmware seals.

## 0.3.1 (2026-11-25)

- On Windows, a radio plugged in by its cable, as `COM3`, written or picked
  from those plugged in: it was taken for a host on the network.

## 0.3.0 (2026-11-25)

meshctl on Android, and radios picked from a list rather than written.

### The Android app

- meshctl as an app of its own, for ARM64 phones and older 32-bit ones: the
  daemon inside, on the phone alone, as in the desktop app.
- Radios over the network, by USB, with a cable or an OTG adapter, and by
  Bluetooth.
- Listening to them with the app closed, if you say so in its settings,
  with a notification that tells it is.
- `meshcore://` links, and links shared to it from the Meshtastic or
  MeshCore apps, open in it to add what they hold.
- Its own icon, in layers as Android's are and in one colour where icons are
  themed; the system's bars in meshctl's colours.

### Adding radios

- How meshctl reaches a radio picked from cards (on the network, by USB,
  by Bluetooth where there is a way), and the radio itself from those plugged
  in or heard nearby; its path still written by hand where there are paths.
- A radio's connection changed in the same words it was added in.

### The panel

- Five more accents: blue, teal, violet, coral, and gray, for the interface
  in one colour.
- On a phone, switches beside what they are, a shade over what is touched
  instead of the browser's blue box, and dialogs with room to write in while
  the keyboard takes half the screen.
- The welcome, About and the language picker say what fits in an app too.

## 0.2.0 (2026-11-25)

Automatic replies, and the panel easier at hand.

### Automatic replies

- If someone writes this, answer with that: a ping, say, with the hops it
  took and the signal it came with. On both meshes, from the daemon, with
  the panel closed too.
- A reaction with the hops, 🎯 come direct, a text, or both, and another
  text if it came direct; the texts with variables from the message (who
  sent it, its hops, its SNR and RSSI, its channel, the date and time),
  signed with 🤖 unless told not to.
- Each where it is given, on any radio: every direct conversation, one
  node's, or a channel, followed wherever it goes on the radio. A message
  two would answer is answered by the first, in an order of their own.
- Kept in check: never the radio's own, MQTT's, a reaction, a room's post
  or another bot's; nothing heard while catching up or long ago; the same
  node once in five minutes, and six a minute. Quiet, all of them, on a
  radio that hears its channel busier than 25% of the time, or as set.
- Their own page among meshctl's settings, each shown as it will go.

### The panel

- The map comes back to the area it was left at, all of it, on a screen
  of any size: a phone shows what a desktop showed.
- The numbers from one to seven and the kangaroo among the suggested
  emojis, as the mesh tells hops with them.
- Number fields with less and more buttons in meshctl's look, again and
  again while held.
- Rows dragged to another place show where they will fall, the others
  making way.
- Many radios on the rail, in a short window, scroll without a bar, with
  meshctl's settings always at its foot.

## 0.1.0 (2026-11-24)

The first release: meshctl as it is, to be tried.

### Radios

- Meshtastic and MeshCore radios, as many as you have, over the network or a
  cable, added, ordered, hidden and changed from the panel; each with its own
  colour and short name on the rail.
- Connected around the clock, and again on their own when the link drops,
  what they hear kept in SQLite, for as long as you say.

### The mesh

- Every node heard, when, how well and how far, on a list and on a map; its
  page with what it says about itself, its position, and what it can be asked
  for: status, telemetry, neighbours, position, its owner, a sensor's readings
  over a time, a room's or a repeater's access, a ping.
- Traceroutes on both meshes, and MeshCore's route discovery, with their
  history; every hop on the map, those that are only deduced marked as such.
- The live view: every packet the radio hears, as it hears it, with the route
  it took.

### Chat

- Channels and direct messages, with their history kept while you were away;
  replies, reactions and resending, and one language of marks for what
  happened to each message, on both meshes.
- MeshCore's rooms, logged into with or without a password.

### Settings

- A Meshtastic radio's user, LoRa, channels, device and modules; a MeshCore
  radio's own settings, channels and regions.
- Nodes, channels and a radio's LoRa added from their links, pasted, scanned
  as a QR code with the camera, or read from a photo.
- meshctl's own: the radios, what it keeps and for how long, and how it looks
  (light or dark, and its accent), kept in its database.

### Running it

- `meshctld`, one binary with the interface inside, for Linux (x86_64,
  aarch64) and macOS; a container image, for amd64 and arm64.
- A desktop app for Windows (portable) and Linux (Flatpak), that runs the
  daemon within itself, keeps listening with its window closed, and opens
  `meshcore://` links.
- The panel installs as an app on a phone, and takes links shared to it.
- An access token, which a proxy in front can add to every request; an API
  that every client uses, documented at `/api/docs`.
- In English and Spanish.
