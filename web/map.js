// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

// The one map of the interface, and all the interface asks of it: to open on
// an element, to show the nodes it is given, and to say which one was picked.
// The Rust side calls these as meshctlMap.open and so on; nothing else here
// is reached from outside. What it shows, words and all, comes from there:
// here it is only drawn.
//
// What is shown is made here, of the page's own elements: pins, popups,
// lists. Where it is drawn is an engine's, which alone knows the library
// underneath: map-leaflet.js, with OpenStreetMap's tiles, or
// map-maplibre.js, with vector maps, as the preferences say. The small maps
// of the pages and the chats are always the first's: a page holds only a
// few of the second's drawings at once.
window.meshctlMap = (() => {
  const engines = { png: window.meshctlLeaflet, vector: window.meshctlMapLibre };
  const smallEngine = window.meshctlLeaflet;
  // Whether this browser cannot draw vector maps: found the first time one
  // is wanted, and from then on its maps are OpenStreetMap's tiles. Told
  // once, as meshctl-vector-failed on the window; the preference stays.
  let vectorFailed = false;
  // A vector map left opening as meshctl last stopped: it brought the app
  // down as it drew (the engine notes it). From then on, never here.
  try {
    if (localStorage.getItem("meshctl-vector-opening")) {
      localStorage.removeItem("meshctl-vector-opening");
      localStorage.setItem("meshctl-vector-broken", "1");
    }
    vectorFailed = !!localStorage.getItem("meshctl-vector-broken");
  } catch (_) {
    // Nothing kept: tried as ever.
  }
  function vectorFails() {
    if (vectorFailed) return;
    vectorFailed = true;
    window.dispatchEvent(new CustomEvent("meshctl-vector-failed"));
  }
  // Whether vector maps can be drawn here, tried now if they never were.
  function vectorWorks() {
    if (vectorFailed || !engines.vector) return false;
    if (!engines.vector.supported()) vectorFails();
    return !vectorFailed;
  }
  // The engine the preferences ask for, as put on the page, if this
  // browser can draw it.
  const engineName = () =>
    document.documentElement.getAttribute("data-map-engine") === "vector" && vectorWorks()
      ? "vector"
      : "png";
  // The engine the map was opened with, what it was opened with, to open it
  // again with another, and which opening is the latest: one whose engine
  // came late gives way.
  let engineOpen = null;
  let opened = null;
  let opening = 0;
  // A route given before the map was there, to draw once it is.
  let pendingRoute;

  // Nodes this close (in pixels) to a click count as clicked: the smallest
  // pins are 20px wide, so those that touch or overlap the one under the
  // pointer join it. A finger covers more, so touch reaches further.
  const PICK_RADIUS = 16;
  const PICK_RADIUS_TOUCH = 26;

  // How long the map stays still before where it is left is kept, in ms.
  const SAVE_AFTER = 1000;
  // How close the map goes to a node shown from its page, at the least.
  const FOCUS_ZOOM = 14;

  let map = null;
  let markers = null;
  // What the Rust side gave last: the nodes, and the words to show them with.
  let shown = { labels: {}, nodes: [], ready: false };
  // Told when a node is picked (its number) or let go (null), and when one of
  // the node's buttons is pressed (its number and what for).
  let pick = null;
  let act = null;
  // The popup on the picked node, while open, and which node that is; and the
  // ring on the node an item of the list stands for.
  let cardPopup = null;
  let popupFor = null;
  let preview = null;
  // The route drawn, if any.
  let routeLayer = null;
  // The traceroute last drawn, so that the view goes to a route once, not at
  // every redrawing; and whether the picked node's popup is put away for it.
  let routeShown = null;
  // The route drawn, as the Rust side gave it, to draw again at each zoom.
  let shownRoute = null;
  let cardAway = false;
  // Where the map was before it went to a route, and the zoom it went to:
  // the route closed with that zoom untouched, the map goes back.
  let beforeRoute = null;

  // Picks a node: its popup shows again, even when it was put away for a
  // route and the node is the one picked already.
  function choose(num) {
    cardAway = false;
    const picked = shown.nodes.find((n) => n.selected);
    if (picked && picked.num === num) {
      showCard();
    } else if (pick) {
      pick(num);
    }
  }
  // Whether the view was already placed: after that it stays where the
  // person leaves it, however the nodes move.
  let placed = false;
  // Where the map was left for the radio: undefined until it is read, null
  // when it never was moved.
  let savedView;
  // Whether the person moved the map: only then is where it is kept.
  let touched = false;
  // Told where the map is left, a while after it stops moving.
  let moved = null;
  let saveTimer = null;
  let allButton = null;
  // The buttons over the map's top left, the zoom's and every node's, taken
  // out of it to be first in the page.
  let corner = null;
  // Told where a waypoint is to be shared, from the map's own menu.
  let onPlaceAt = null;
  // The waypoints, as the Rust side gave them last, their layer, and the
  // popup on one, while open, and which one.
  let shownWaypoints = { labels: {}, waypoints: [], add: false };
  let waypointLayer = null;
  let fenceLayer = null;
  let waypointPopup = null;
  let waypointPopupFor = null;

  // A key used on the page gives a map pressed its focus ring back, as
  // `create` says.
  document.addEventListener("keydown", (event) => {
    if (["Control", "Alt", "Shift", "Meta", "AltGraph"].includes(event.key)) return;
    if (event.ctrlKey || event.metaKey || event.altKey) return;
    for (const map of document.querySelectorAll(".map.pointed")) map.classList.remove("pointed");
  });

  // A colour of the interface's, as the style sheet has it now.
  const color = (name) =>
    getComputedStyle(document.body).getPropertyValue(name).trim();

  // An element with a class and, if given, its text.
  function element(tag, className, text) {
    const made = document.createElement(tag);
    if (className) made.className = className;
    if (text !== undefined) made.textContent = text;
    return made;
  }

  // A button to trace a route, while the radio keeps from tracing another:
  // off, saying so on hovering, filling up until it can, then on again.
  function paced(button, wait) {
    if (!wait || wait.left <= 0) return;
    button.disabled = true;
    button.title = wait.text;
    button.classList.add("filling");
    const fill = element("i", "fill");
    const filled = 100 - (Math.min(wait.left, wait.interval) * 100) / wait.interval;
    fill.style.width = `${filled}%`;
    fill.style.transition = `width ${wait.left}s linear`;
    button.append(fill);
    // Laid out as it is now first, so that it grows from there.
    requestAnimationFrame(() =>
      requestAnimationFrame(() => {
        fill.style.width = "100%";
      }),
    );
    setTimeout(() => {
      button.disabled = false;
      button.removeAttribute("title");
      button.classList.remove("filling");
      fill.remove();
    }, wait.left * 1000);
  }

  // A longitude within -180 and 180.
  const wrapLon = (lon) => ((((lon + 180) % 360) + 360) % 360) - 180;

  // The area a circle takes, in metres around a point, as [[south, west],
  // [north, east]].
  function circleBounds(lat, lon, metres) {
    const dLat = metres / 111320;
    const dLon = metres / (111320 * Math.max(Math.cos((lat * Math.PI) / 180), 0.01));
    return [[lat - dLat, lon - dLon], [lat + dLat, lon + dLon]];
  }

  // The pin of a place, its point at its foot, where the place is.
  const placePin = (icon) => ({
    html: `<span class="mc-picked">${icon}</span>`,
    size: [36, 36],
    anchor: [18, 34],
  });

  // Opens the map on an element, with the engine the preferences ask for:
  // at once, or once it is loaded. What comes meanwhile is kept, and drawn
  // then.
  function open(target, onPick, onAct, onMoved, onPlace) {
    close();
    opened = { target, onPick, onAct, onMoved, onPlace };
    // A first view to come, read now: what comes while the engine loads is
    // kept for it.
    savedView = undefined;
    touched = false;
    placed = false;
    const name = engineName();
    const engine = engines[name];
    const token = ++opening;
    // Vector maps failing, MapLibre not loaded or with no WebGL after all:
    // the map opened again, with the tiles.
    const fail = (error) => {
      if (token !== opening) return;
      console.warn("meshctl: no vector maps here", error);
      vectorFails();
      open(target, onPick, onAct, onMoved, onPlace);
    };
    const build = () => {
      if (token !== opening) return;
      engineOpen = name;
      try {
        create(engine, target, onPick, onAct, onMoved, onPlace);
      } catch (error) {
        if (name !== "vector" || map) throw error;
        fail(error);
      }
    };
    if (engine.ready) engine.ready().then(build, fail);
    else build();
  }

  function create(engine, target, onPick, onAct, onMoved, onPlace) {
    map = engine.create(target);
    onPlaceAt = onPlace;
    map.control(allControl());
    // Its buttons at the top left first in the page, before the map's own
    // menu under them and the map itself, as they are seen, for the Tab
    // key: they stay where they are, the page's corner being the map's.
    corner = target.querySelector(".leaflet-top.leaflet-left, .maplibregl-ctrl-top-left");
    if (corner) target.parentElement.prepend(corner);
    labelZoom();
    moved = onMoved;
    // The person moving the map, not the map moving itself: from then on,
    // where it is left is kept, and a view read late does not move it.
    for (const kind of ["pointerdown", "wheel", "keydown"]) {
      target.addEventListener(kind, () => (touched = true), { passive: true });
    }
    // Leaflet focuses the map itself as it is pressed, which a browser
    // takes for the keyboard's doing when a key was the last thing pressed,
    // as one to reload the page: the ring would show for a click. Pressed,
    // it has none until a key is used on the page: Tab back to it, or its
    // arrows. Not for one alone that goes with others, as to change tabs,
    // which gives it its focus back as it was.
    target.addEventListener("pointerdown", () => target.classList.add("pointed"), {
      passive: true,
    });
    map.on("moveend", () => {
      if (!touched) return;
      clearTimeout(saveTimer);
      saveTimer = setTimeout(save, SAVE_AFTER);
    });
    fenceLayer = map.layer();
    trackLayer = map.layer();
    waypointLayer = map.layer();
    markers = map.layer();
    drawn.clear();
    spotLayer = map.layer();
    preview = map.layer();
    pick = onPick;
    act = onAct;
    map.setView(20, 0, 2);
    showSpot();
    // A click off every node lets the picked one go.
    map.on("click", (click) => {
      if (pickAt(click, click.event)) return;
      // Or, a link being worked out, is where one of its ends goes.
      if (clickedAt) clickedAt(click.lat, wrapLon(click.lon));
      else if (pick) pick(null);
    });
    // A route keeps its sides a few pixels apart, whatever the zoom.
    // Not with an engine that moves it aside itself, at any zoom.
    map.on("zoomend", () => {
      if (!offsetting()) drawRoute();
    });
    // The ring of a node in the overlap list goes as the map zooms: the list
    // is gone by then, and the ring would grow with the zoom's animation.
    map.on("zoomstart", () => showPreview(null));
    // Escape on the map, which the engine keeps from reaching the page, takes
    // the route away as it does elsewhere.
    map.on("keydown", (event) => {
      if (event.key === "Escape") {
        act && act(0, "unroute");
      }
    });
    // The map's own menu, a right click or a long touch: a waypoint shared
    // there, where the radio can share one.
    map.on("contextmenu", (click) => {
      if (!shownWaypoints.add || !onPlaceAt) return;
      const button = element("button", "mc-place-add", shownWaypoints.labels.add);
      button.type = "button";
      const at = { lat: click.lat, lon: wrapLon(click.lon) };
      button.addEventListener("click", (event) => {
        map.stop(event);
        map.closePopup();
        onPlaceAt(at.lat, at.lon);
      });
      keepClear(
        map.popup(click.lat, click.lon, button, {
          className: "mc-place-popup",
          closeButton: false,
          offset: [0, -2],
        }),
      );
    });
    // The node's popup closed by the person, not by another opening in its
    // place: the node is let go.
    map.on("popupclose", (popup) => {
      if (popup && popup === waypointPopup) {
        waypointPopup = null;
        waypointPopupFor = null;
      }
      if (popup && popup === cardPopup) {
        cardPopup = null;
        popupFor = null;
        pick && pick(null);
      }
      showPreview(null);
    });
    // What came while it was being opened, and what it had before, drawn.
    drawTracks();
    drawMarkers();
    drawWaypoints();
    labelAll();
    drawLink();
    drawCoverages();
    centre();
    centreWaypoint();
    place();
    showCard();
    if (pendingRoute !== undefined) {
      const kept = pendingRoute;
      pendingRoute = undefined;
      route(kept);
    }
  }

  // The look the preferences ask for, as they or the system's theme change:
  // another engine, the map opened again where it is; another theme or
  // colours, the style again.
  function restyle() {
    if (!opened) return;
    if (map && engineName() !== engineOpen) {
      const was = map.bounds();
      const { target, onPick, onAct, onMoved, onPlace } = opened;
      const keptRoute = shownRoute;
      open(target, onPick, onAct, onMoved, onPlace);
      savedView = was;
      if (keptRoute) pendingRoute = JSON.stringify(keptRoute);
      return;
    }
    if (map && map.restyle) map.restyle();
    for (const picking of pickers.values()) {
      if (picking.map.restyle) picking.map.restyle();
    }
  }
  new MutationObserver(restyle).observe(document.documentElement, {
    attributes: true,
    attributeFilter: ["data-theme", "data-map-theme", "data-map-colors", "data-map-engine"],
  });
  matchMedia("(prefers-color-scheme: dark)").addEventListener("change", restyle);

  // A place shown on the map rather than a node, as one shared in a
  // conversation: the map centred there, with a pin, once it is there.
  let spotted = null;
  let spotLayer = null;

  function spot(lat, lon, icon) {
    spotted = { lat, lon, icon };
    showSpot();
  }

  function showSpot() {
    if (!map || !spotted) return;
    const { lat, lon, icon } = spotted;
    spotted = null;
    spotLayer.clear();
    spotLayer.marker(lat, lon, { ...placePin(icon), interactive: false });
    placed = true;
    map.setView(lat, lon, Math.max(map.zoom(), FOCUS_ZOOM), false);
  }

  // A radio link being worked out: its two ends, each a round mark with
  // its letter, and the line between them, coloured as clear as it is. And,
  // meanwhile, where a click off every node goes.
  // The coverages shown: each an image over the map, under every line.
  let coverageLayer = null;
  let shownCoverages = [];
  // Whether they are wanted alone on the map, the nodes away.
  let coveragesAlone = false;

  // As JSON: {alone, shown: [{url, south, west, north, east, name, site:
  // [lat, lon] | null}]}: whether they are alone on the map, the images'
  // addresses and edges, and where each antenna is, marked unless left out.
  function coverages(json) {
    const before = linkAlone();
    const got = json ? JSON.parse(json) : { alone: false, shown: [] };
    shownCoverages = got.shown;
    coveragesAlone = got.alone;
    if (map && linkAlone() !== before) aloneChanged();
    drawCoverages();
  }

  function drawCoverages() {
    if (!map) return;
    if (!coverageLayer) coverageLayer = map.layer();
    coverageLayer.clear();
    for (const c of shownCoverages) {
      coverageLayer.image(c.url, [[c.south, c.west], [c.north, c.east]], 1);
    }
    for (const c of shownCoverages) {
      if (!c.site) continue;
      const tip = element("div", "mc-tip-title");
      tip.append(element("span", "", c.name));
      coverageLayer.marker(c.site[0], c.site[1], {
        html: '<span class="mc-coverage-site"></span>',
        size: [14, 14],
        anchor: [7, 7],
        tooltip: tip,
        tooltipAnchor: [0, -7],
        // Under every pin: the node it may be on says more.
        z: -100,
      });
    }
  }

  let linkLayer = null;
  let shownLink = null;
  let clickedAt = null;

  const LINK_COLOR = {
    clear: "--mc-route-good",
    partial: "--mc-route-fair",
    blocked: "--mc-route-poor",
  };

  // Told `(lat, lon)` of a click off every node, or null for the usual: the
  // node picked let go.
  function clicks(callback) {
    clickedAt = callback || null;
  }

  // As JSON: {a: [lat, lon] | null, b: [lat, lon] | null, state: "clear" |
  // "partial" | "blocked" | null}, null while not known; or null, none.
  // Both ends placed, or the coverages wanted alone: the link and the
  // coverages alone on the map, every node, waypoint and route away, and
  // back as an end is cleared or the coverages let go.
  const linkAlone = () => coveragesAlone || !!(shownLink && shownLink.a && shownLink.b);

  // The nodes, waypoints and route away or back. Away, so are their popups
  // and the list of those overlapping: nothing left to click there.
  function aloneChanged() {
    drawTracks();
    drawMarkers();
    drawWaypoints();
    drawRoute();
    showCard();
    showWaypointCard(false);
    if (linkAlone()) map.closePopup();
  }

  function link(json) {
    const before = linkAlone();
    shownLink = json ? JSON.parse(json) : null;
    if (map && linkAlone() !== before) aloneChanged();
    drawLink();
  }

  function drawLink() {
    if (linkLayer) linkLayer.remove();
    linkLayer = null;
    if (!map || !shownLink) return;
    linkLayer = map.layer();
    const { a, b, state } = shownLink;
    if (a && b) {
      linkLayer.line([a, b], { color: color("--mc-route-casing"), weight: 7, opacity: 0.85 });
      linkLayer.line([a, b], {
        color: color(LINK_COLOR[state] || "--mc-route-unknown"),
        weight: 3,
        opacity: 0.95,
        // Dashed until it is known how clear it is.
        dash: state ? null : "8 6",
      });
    }
    for (const [at, letter] of [[a, "A"], [b, "B"]]) {
      if (!at) continue;
      linkLayer.marker(at[0], at[1], {
        html: `<span class="mc-link-end">${letter}</span>`,
        size: [26, 26],
        anchor: [13, 13],
        // Over every pin, the node it may be on too.
        z: 3000,
        interactive: false,
      });
    }
  }

  // The tracks drawn, as the Rust side gave them last: [{num, color,
  // points: [{lat, lon, when}]}], each the oldest first, its colour the
  // node's own.
  let shownTracks = [];
  let trackLayer = null;

  function tracks(json) {
    shownTracks = JSON.parse(json);
    drawTracks();
  }

  // How opaque a stretch of a track is, from the oldest to the latest: the
  // way it went reads from where it fades.
  const trackOpacity = (i, n) => (n < 2 ? 1 : 0.3 + (0.7 * i) / (n - 1));

  // Draws a node's track on a layer: a line in its colour over a band of
  // the map's casing, fading back, a dot on each place but the latest, the
  // node's pin being there, telling when on hovering.
  // A node's colour as its name is written in, kept within a lightness that
  // reads on the theme's maps, as rgb: what every engine draws with.
  function nameColor(hex) {
    const probe = element("span");
    probe.style.color =
      `oklch(from ${hex} clamp(var(--mc-name-l-min), l, var(--mc-name-l-max)) ` +
      "min(c, var(--mc-avatar-c-max)) h)";
    document.body.append(probe);
    const said = getComputedStyle(probe).color;
    probe.remove();
    const canvas = document.createElement("canvas");
    canvas.width = canvas.height = 1;
    const paint = canvas.getContext("2d", { willReadFrequently: true });
    paint.fillStyle = hex;
    paint.fillStyle = said;
    paint.fillRect(0, 0, 1, 1);
    const [r, g, b] = paint.getImageData(0, 0, 1, 1).data;
    return `rgb(${r}, ${g}, ${b})`;
  }

  function drawTrack(layer, given, dots) {
    const track = { ...given, color: nameColor(given.color) };
    const casing = color("--mc-route-casing");
    const points = track.points;
    const n = points.length;
    for (let i = 1; i < n; i++) {
      const stretch = [
        [points[i - 1].lat, points[i - 1].lon],
        [points[i].lat, points[i].lon],
      ];
      const opacity = trackOpacity(i, n);
      layer.line(stretch, { color: casing, weight: 6, opacity: 0.6 * opacity });
      layer.line(stretch, { color: track.color, weight: 3, opacity });
    }
    if (!dots) return;
    points.slice(0, -1).forEach((point, i) => {
      const dot = element("span", "mc-track-dot");
      dot.style.setProperty("--track", track.color);
      dot.style.opacity = String(trackOpacity(i, n));
      layer.marker(point.lat, point.lon, {
        html: dot.outerHTML,
        size: [10, 10],
        anchor: [5, 5],
        tooltip: point.when,
        z: -100,
      });
    });
  }

  function drawTracks() {
    if (!trackLayer) return;
    trackLayer.clear();
    if (linkAlone()) return;
    for (const track of shownTracks) drawTrack(trackLayer, track, true);
  }

  function close() {
    opening++;
    opened = null;
    engineOpen = null;
    if (map) map.remove();
    map = null;
    // Out of the map, it does not go with it.
    if (corner) corner.remove();
    corner = null;
    spotLayer = null;
    markers = null;
    drawn.clear();
    trackLayer = null;
    waypointLayer = null;
    fenceLayer = null;
    waypointPopup = null;
    waypointPopupFor = null;
    onPlaceAt = null;
    pick = null;
    act = null;
    cardPopup = null;
    popupFor = null;
    preview = null;
    routeLayer = null;
    shownRoute = null;
    // The link stays, drawn again on the map opened anew.
    linkLayer = null;
    coverageLayer = null;
    beforeRoute = null;
    // A map opened anew takes in the route it shows, as for the first time.
    routeShown = null;
  }

  // The nodes near a point of the map's, the nearest first.
  function nodesNear(point, radius) {
    return visible()
      .map((node) => {
        const at = map.toPoint(node.lat, node.lon);
        return { node, distance: Math.hypot(at.x - point.x, at.y - point.y) };
      })
      .filter(({ distance }) => distance <= radius)
      .sort((a, b) => a.distance - b.distance)
      .map(({ node }) => node);
  }

  // The waypoints near a point of the map's, the nearest first.
  function waypointsNear(point, radius) {
    return shownWaypoints.waypoints
      .map((waypoint) => {
        const at = map.toPoint(waypoint.lat, waypoint.lon);
        return { waypoint, distance: Math.hypot(at.x - point.x, at.y - point.y) };
      })
      .filter(({ distance }) => distance <= radius)
      .sort((a, b) => a.distance - b.distance)
      .map(({ waypoint }) => waypoint);
  }

  // Opens a waypoint's popup, letting whatever was picked go.
  function openWaypoint(id) {
    waypointPopupFor = id;
    showWaypointCard(true);
  }

  // Picks the node or waypoint under a click, or offers a list when
  // several overlap there. False when there is none within reach, as with
  // the nodes and waypoints away for a link or the coverages alone.
  function pickAt(point, event) {
    if (linkAlone()) return false;
    const touch = event && event.pointerType
      ? event.pointerType !== "mouse"
      : matchMedia("(pointer: coarse)").matches;
    const radius = touch ? PICK_RADIUS_TOUCH : PICK_RADIUS;
    const found = nodesNear(point, radius);
    const waypoints = waypointsNear(point, radius);
    if (found.length + waypoints.length === 0) return false;
    if (found.length === 1 && waypoints.length === 0) {
      choose(found[0].num);
    } else if (found.length === 0 && waypoints.length === 1) {
      openWaypoint(waypoints[0].id);
    } else {
      const at = map.toLatLon(point.x, point.y);
      showPicker(found, waypoints, at.lat, at.lon);
    }
    return true;
  }

  // A ring on the node an item of the list stands for.
  function showPreview(node) {
    if (!preview) return;
    preview.clear();
    if (!node) return;
    preview.ring(node.lat, node.lon, 12, { color: color("--mc-primary"), weight: 3 });
  }

  // A node's colour, as the style sheet gives it to its kind.
  function dot(node) {
    return element("span", `mc-dot ${node.kind}`);
  }

  // How long ago a node was heard, as the panel writes it (its `ago`):
  // seconds, minutes, hours or days; nothing if never.
  function seen(node) {
    if (node.last_heard == null) return "";
    const s = Math.max(0, Math.floor(Date.now() / 1000) - node.last_heard);
    if (s < 60) return `${s} s`;
    if (s < 3600) return `${Math.floor(s / 60)} min`;
    if (s < 86400) return `${Math.floor(s / 3600)} h`;
    return `${Math.floor(s / 86400)} d`;
  }

  // How big a node's pin is: bigger with an icon, for what its role is, and
  // for the radio's own.
  function pinSize(node) {
    // Those that serve the mesh, and MeshCore's rooms and sensors, larger.
    if (["router", "room", "sensor"].includes(node.role)) return 32;
    if (node.role) return 28;
    return node.kind === "local" ? 24 : 20;
  }

  // What hovering a node says: who it is, and how it is heard.
  function tip(node) {
    const box = element("div");
    const title = element("div", "mc-tip-title");
    if (node.short) title.append(element("strong", "", node.short));
    title.append(element("span", "", node.name));
    box.append(title);
    if (node.heard) box.append(element("div", "mc-tip-heard", node.heard));
    return box;
  }

  // A node's pin: a dot of its kind's colour, with its role's icon on it.
  function pin(node) {
    const size = pinSize(node);
    const classes = ["mc-pin", node.kind];
    if (node.role) classes.push(`role-${node.role}`);
    if (node.direct) classes.push("heard-direct");
    if (node.selected) classes.push("selected");
    return {
      html: `<span class="${classes.join(" ")}"><i></i></span>`,
      size: [size, size],
      anchor: [size / 2, size / 2],
      tooltipAnchor: [0, -size / 2],
    };
  }

  // The list of the nodes, and waypoints, that overlap where a click fell.
  function showPicker(found, waypoints, lat, lon) {
    const labels = shown.labels;
    const box = element("div", "mc-picker");
    const head = element("div", "mc-picker-head");
    // Nodes, or nodes and waypoints: then only how many.
    const here = waypoints.length ? shownWaypoints.labels.here : labels.here;
    head.append(element("p", "", here.replace("{n}", found.length + waypoints.length)));
    // Zooming in on the group separates its dots, handier than a long list.
    const zoom = element("button", "mc-picker-zoom");
    zoom.append(element("i"));
    zoom.type = "button";
    zoom.title = labels.zoom;
    zoom.setAttribute("aria-label", labels.zoom);
    zoom.addEventListener("click", (event) => {
      map.stop(event);
      showPreview(null);
      map.closePopup();
      // Quick: the group is near, there is no need to fly far.
      map.fit([...found, ...waypoints].map((n) => [n.lat, n.lon]), {
        padding: 60,
        maxZoom: 18,
        fly: true,
        duration: 0.5,
      });
    });
    head.append(zoom);
    const list = element("ul", "mc-picker-list");
    for (const node of found) {
      const item = element("li");
      const button = element("button", "mc-picker-item");
      button.type = "button";
      const name = element("span", "mc-picker-name");
      if (node.short) name.append(element("strong", "", node.short));
      name.append(element("span", "", node.name));
      button.append(dot(node), name, element("span", "mc-picker-seen", seen(node)));
      button.addEventListener("mouseenter", () => showPreview(node));
      button.addEventListener("focus", () => showPreview(node));
      button.addEventListener("mouseleave", () => showPreview(null));
      button.addEventListener("click", (event) => {
        map.stop(event);
        map.closePopup();
        choose(node.num);
      });
      item.append(button);
      list.append(item);
    }
    // The waypoints after the nodes, by their emoji.
    for (const waypoint of waypoints) {
      const item = element("li");
      const button = element("button", "mc-picker-item");
      button.type = "button";
      const name = element("span", "mc-picker-name");
      name.append(element("strong", "", waypoint.name));
      button.append(
        element("span", "mc-picker-emoji", waypoint.icon),
        name,
        element("span", "mc-picker-seen", shownWaypoints.labels.waypoint || ""),
      );
      button.addEventListener("mouseenter", () => showPreview(waypoint));
      button.addEventListener("focus", () => showPreview(waypoint));
      button.addEventListener("mouseleave", () => showPreview(null));
      button.addEventListener("click", (event) => {
        map.stop(event);
        map.closePopup();
        openWaypoint(waypoint.id);
      });
      item.append(button);
      list.append(item);
    }
    box.append(head, list);
    // No cross: a click anywhere else closes it, as picking a node does.
    keepClear(
      map.popup(lat, lon, box, {
        className: "mc-picker-popup",
        maxWidth: 300,
        closeButton: false,
      }),
    );
  }

  // What the popup of the picked node tells that goes with the time, as
  // JSON: {num, facts: [{icon, label, value, wide, clamped}], paced}, read
  // as the clock ticks; none, with none picked. Apart from the nodes, so
  // that the time does not draw them all again.
  let timely = null;

  function pickedFacts(json) {
    timely = json ? JSON.parse(json) : null;
    if (map) showCard();
  }

  // What the popup of a node says, and its buttons.
  function card(node) {
    const labels = shown.labels;
    const more = timely && timely.num === node.num ? timely : { facts: [], paced: null };
    const box = element("div", "mc-card");
    const head = element("div", "mc-card-head");
    head.append(dot(node));
    const title = element("div", "mc-card-title");
    title.append(element("strong", "", node.name));
    title.append(element("span", "mc-card-id", node.short ? `${node.short} · ${node.id}` : node.id));
    head.append(title);
    const facts = element("dl", "mc-card-facts");
    for (const fact of more.facts) {
      const pair = element("div", fact.wide ? "wide" : "");
      const term = element("dt");
      // One of the bundled Tabler icons, by its name.
      const icon = element("span", "mc-icon");
      icon.style.setProperty(
        "--icon",
        `url(/tabler-icons-3.51.0/icons/outline/${fact.icon}.svg)`,
      );
      icon.setAttribute("aria-hidden", "true");
      term.append(icon, fact.label);
      const value = element("dd", fact.clamped ? "clamped" : "", fact.value);
      // Cut at a few lines: whole on hovering.
      if (fact.clamped) value.title = fact.value;
      pair.append(term, value);
      facts.append(pair);
    }
    const buttons = element("div", "mc-card-buttons");
    for (const [what, label, primary] of [
      ["page", labels.page, false],
      ["chat", labels.chat, true],
    ]) {
      // Not written to, the chat is not offered.
      if (what === "chat" && node.writable === false) continue;
      // Written to but read by nobody, it tells: offered, as on its page,
      // with the bubble crossed out and not as the thing to do.
      const unread = what === "chat" && node.unmessagable;
      const button = element("button", primary && !unread ? "primary" : "", label);
      button.type = "button";
      if (unread) {
        const icon = element("span", "mc-icon");
        icon.style.setProperty("--icon", "url(/tabler-icons-3.51.0/icons/outline/message-off.svg)");
        icon.setAttribute("aria-hidden", "true");
        button.prepend(icon);
        button.classList.add("unheeded");
        button.title = labels.unmessagable;
      }
      button.addEventListener("click", (event) => {
        map.stop(event);
        act && act(node.num, what);
      });
      buttons.append(button);
    }
    box.append(head, facts, buttons);
    // Its route: to show, to hide, to trace, or being traced; and, beside
    // one to show or hide, a new one to trace.
    if (node.route) {
      const routes = element("div", "mc-card-buttons");
      const button = element("button", "mc-card-route", labels[node.route]);
      button.type = "button";
      button.disabled = node.route === "tracing";
      button.setAttribute("aria-pressed", String(node.route === "hide"));
      button.addEventListener("click", (event) => {
        map.stop(event);
        act && act(node.num, "route");
      });
      routes.append(button);
      if (node.route === "trace") {
        paced(button, more.paced);
      }
      if (node.retrace) {
        const again = element("button", "mc-card-route", labels.retrace);
        again.type = "button";
        again.addEventListener("click", (event) => {
          map.stop(event);
          act && act(node.num, "retrace");
        });
        paced(again, more.paced);
        routes.append(again);
      }
      box.append(routes);
    }
    return box;
  }

  // The popup on the picked node, open, current, or closed if there is none.
  function showCard() {
    const picked = shown.nodes.find((n) => n.selected);
    // None picked, its popup put away for its route, or the nodes away for
    // a link or the coverages alone: no popup.
    if (!picked || cardAway || linkAlone()) {
      if (cardPopup) {
        const open = cardPopup;
        cardPopup = null;
        popupFor = null;
        map.closePopup(open);
      }
      return;
    }
    const content = card(picked);
    if (cardPopup && popupFor === picked.num) {
      // Drawn again in place, as it is: neither how far it was scrolled nor
      // where the map was left moves, as setting its content would, and pan
      // the map to it again. Only where the node is, if it moved.
      cardPopup.content().replaceChildren(...content.childNodes);
      const at = cardPopup.at();
      if (at.lat !== picked.lat || at.lon !== picked.lon) {
        cardPopup.move(picked.lat, picked.lon);
      } else {
        cardPopup.reposition();
      }
      return;
    }
    // Whatever popup was open closes as this one opens, and that is no
    // letting go of anything.
    cardPopup = null;
    cardPopup = map.popup(picked.lat, picked.lon, content, {
      className: "mc-node-popup",
      maxWidth: 320,
      // Never taller than the map leaves, as on a phone on its side: what
      // does not fit scrolls within it, the legend under it left clear.
      maxHeight: Math.max(160, map.size().y - 150),
      offset: [0, -6],
    });
    keepClear(cardPopup);
    popupFor = picked.num;
  }

  // What to show, as JSON: {labels: {page, chat, unmessagable, here, zoom},
  // nodes: [{num, id, name, short, last_heard, heard, lat, lon,
  // kind, selected, writable, unmessagable}]}, kind one of local, direct,
  // near and far. The first time there are nodes, the view goes to the
  // radio's own, or to them all.
  // The nodes on the map: while a route is shown, only those on it, and the
  // one picked, so that the route reads clear of the rest.
  function visible() {
    if (!shownRoute || !shownRoute.nodes) return shown.nodes;
    const on = new Set(shownRoute.nodes);
    return shown.nodes.filter((node) => on.has(node.num) || node.selected);
  }

  function nodes(json) {
    const next = JSON.parse(json);
    // Another radio's nodes being read: the last one's stay drawn meanwhile,
    // not an empty map for a moment, but the map is not placed by them.
    if (!next.ready && next.nodes.length === 0) {
      shown = { ...shown, ready: false };
      return;
    }
    shown = next;
    if (!map) return;
    drawMarkers();
    labelAll();
    centre();
    place();
    showCard();
  }

  // The waypoints to show, as JSON: {labels: {add, edit, deleteAll,
  // deleteHere, locked}, add, waypoints: [{id, lat, lon, icon, name,
  // description, facts: [{icon, label, value}], locked, editable, fence:
  // {radius, area: [[south, west], [north, east]]}}]}: add whether the map's
  // menu offers to share one, editable whether this one can be changed and
  // deleted for everyone, fence the circle, in metres, or the box around
  // it, if any.
  function waypoints(json) {
    shownWaypoints = JSON.parse(json);
    if (!map) return;
    drawWaypoints();
    showWaypointCard();
    centreWaypoint();
  }

  // A waypoint's pin: its emoji, on a disc that stands out from the map.
  function waypointPin(waypoint) {
    const pin = element("span", "mc-waypoint");
    pin.append(element("span", "", waypoint.icon));
    return pin.outerHTML;
  }

  function waypointTip(waypoint) {
    const box = element("div");
    const title = element("div", "mc-tip-title");
    title.append(element("span", "", waypoint.name));
    box.append(title);
    if (waypoint.description) box.append(element("div", "mc-tip-heard", waypoint.description));
    return box;
  }

  function drawWaypoints() {
    waypointLayer.clear();
    fenceLayer.clear();
    if (linkAlone()) return;
    // Fences in the accent, dashed and faintly filled: an area, not a road.
    const fence = {
      color: color("--mc-primary"),
      weight: 2,
      opacity: 0.8,
      dash: "6 5",
      fill: color("--mc-primary"),
      fillOpacity: 0.07,
    };
    for (const waypoint of shownWaypoints.waypoints) {
      if (waypoint.fence && waypoint.fence.radius) {
        fenceLayer.circle(waypoint.lat, waypoint.lon, waypoint.fence.radius, fence);
      }
      if (waypoint.fence && waypoint.fence.area) {
        fenceLayer.rect(waypoint.fence.area, fence);
      }
    }
    for (const waypoint of shownWaypoints.waypoints) {
      waypointLayer.marker(waypoint.lat, waypoint.lon, {
        html: waypointPin(waypoint),
        size: [30, 30],
        anchor: [15, 15],
        tooltipAnchor: [0, -15],
        tooltip: waypointTip(waypoint),
        // Under the nodes, which are what the map is for; a click on it
        // reaches the map, which looks for all that is near.
        z: -100,
      });
    }
  }

  // What the popup of a waypoint says, and its buttons.
  function waypointCard(waypoint) {
    const labels = shownWaypoints.labels;
    const box = element("div", "mc-card mc-waypoint-card");
    const head = element("div", "mc-card-head");
    head.append(element("span", "mc-waypoint-icon", waypoint.icon));
    const title = element("div", "mc-card-title");
    title.append(element("strong", "", waypoint.name));
    if (waypoint.locked) title.append(element("span", "mc-card-id", labels.locked));
    if (waypoint.local) title.append(element("span", "mc-card-id", labels.localTag));
    head.append(title);
    box.append(head);
    if (waypoint.description) {
      box.append(element("p", "mc-waypoint-description", waypoint.description));
    }
    const facts = element("dl", "mc-card-facts");
    for (const fact of waypoint.facts) {
      const pair = element("div", fact.wide ? "wide" : "");
      const term = element("dt");
      const icon = element("span", "mc-icon");
      icon.style.setProperty(
        "--icon",
        `url(/tabler-icons-3.51.0/icons/outline/${fact.icon}.svg)`,
      );
      icon.setAttribute("aria-hidden", "true");
      term.append(icon, fact.label);
      pair.append(term, element("dd", "", fact.value));
      facts.append(pair);
    }
    box.append(facts);
    // The latest nodes gone in or out of its fence.
    if (waypoint.crossings && waypoint.crossings.length) {
      const crossed = element("div", "mc-crossings");
      const title = element("p", "mc-crossings-title");
      const icon = element("span", "mc-icon");
      icon.style.setProperty("--icon", "url(/tabler-icons-3.51.0/icons/outline/history.svg)");
      icon.setAttribute("aria-hidden", "true");
      title.append(icon, labels.crossings);
      crossed.append(title);
      const list = element("ul");
      for (const crossing of waypoint.crossings) {
        const row = element("li", crossing.entered ? "in" : "out");
        const who = element("span", "mc-crossing-who");
        who.append(element("strong", "", crossing.who), " ", crossing.said);
        row.append(element("i"), who, element("span", "mc-crossing-ago", crossing.ago));
        list.append(row);
      }
      crossed.append(list);
      box.append(crossed);
    }
    const buttons = element("div", "mc-card-buttons");
    // One of meshctl's alone is edited and deleted, no more; one on the
    // mesh, deleted for everyone where the radio may, or here.
    const actions = waypoint.local
      ? [["waypoint-edit", labels.edit, true], ["waypoint-forget", labels.delete, false]]
      : waypoint.editable
        ? [["waypoint-edit", labels.edit, true], ["waypoint-delete", labels.deleteAll, false]]
        : [];
    if (!waypoint.local) actions.push(["waypoint-forget", labels.deleteHere, false]);
    for (const [what, label, primary] of actions) {
      const button = element("button", primary ? "primary" : "", label);
      button.type = "button";
      button.addEventListener("click", (event) => {
        map.stop(event);
        act && act(waypoint.id, what);
      });
      buttons.append(button);
    }
    box.append(buttons);
    // Its fence told of, or not: as the route button of a node's.
    if (waypoint.watched !== null && waypoint.watched !== undefined) {
      const watch = element(
        "button",
        "mc-card-route",
        waypoint.watched ? labels.unwatch : labels.watch,
      );
      watch.type = "button";
      watch.setAttribute("aria-pressed", String(waypoint.watched));
      watch.addEventListener("click", (event) => {
        map.stop(event);
        act && act(waypoint.id, waypoint.watched ? "waypoint-unwatch" : "waypoint-watch");
      });
      box.append(watch);
    }
    return box;
  }

  // The popup on the waypoint picked, opened (open), current, or closed if
  // it is gone.
  function showWaypointCard(open) {
    if (waypointPopupFor === null) return;
    const waypoint = shownWaypoints.waypoints.find((w) => w.id === waypointPopupFor);
    if (!waypoint || linkAlone()) {
      if (waypointPopup) map.closePopup(waypointPopup);
      waypointPopup = null;
      waypointPopupFor = null;
      return;
    }
    const content = waypointCard(waypoint);
    if (waypointPopup && !open) {
      waypointPopup.content().replaceChildren(...content.childNodes);
      waypointPopup.move(waypoint.lat, waypoint.lon);
      return;
    }
    if (!open) return;
    // Whatever was picked is let go: one popup at a time.
    const id = waypointPopupFor;
    if (cardPopup) {
      const shown = cardPopup;
      cardPopup = null;
      popupFor = null;
      map.closePopup(shown);
      pick && pick(null);
    }
    waypointPopupFor = id;
    waypointPopup = map.popup(waypoint.lat, waypoint.lon, content, {
      className: "mc-node-popup",
      maxWidth: 320,
      maxHeight: Math.max(160, map.size().y - 150),
      offset: [0, -12],
    });
    keepClear(waypointPopup);
  }

  // A waypoint to show, from its notification: the map goes to it once it
  // has it, with its popup open.
  let focusWaypointOn = null;

  function focusWaypoint(id) {
    focusWaypointOn = id;
    centreWaypoint();
  }

  function centreWaypoint() {
    if (!map || focusWaypointOn === null) return;
    const waypoint = shownWaypoints.waypoints.find((w) => w.id === focusWaypointOn);
    if (!waypoint) return;
    focusWaypointOn = null;
    placed = true;
    map.setView(waypoint.lat, waypoint.lon, Math.max(map.zoom(), FOCUS_ZOOM), false);
    waypointPopupFor = waypoint.id;
    showWaypointCard(true);
  }

  // The area the map shows now, as JSON {south, west, north, east}, within
  // the world; null with no map.
  function bounds() {
    if (!map) return null;
    const b = map.bounds();
    return JSON.stringify({
      south: Math.max(b.south, -90),
      west: Math.max(b.west, -180),
      north: Math.min(b.north, 90),
      east: Math.min(b.east, 180),
    });
  }

  // A node to show, asked for from elsewhere, as its page: the map goes to
  // it once it has it, instead of to where it was left.
  let focusOn = null;

  function focus(num) {
    focusOn = num;
    centre();
  }

  function centre() {
    if (!map || focusOn === null) return;
    const node = shown.nodes.find((n) => n.num === focusOn);
    if (!node) return;
    focusOn = null;
    placed = true;
    map.setView(node.lat, node.lon, Math.max(map.zoom(), FOCUS_ZOOM), false);
    // Its popup, opened before, fitted in again now that it is centred:
    // over it, it could be left above the map. Once, here; never as it is
    // only drawn again.
    if (cardPopup) keepClear(cardPopup);
  }

  // The nodes' markers as drawn, by node: {handle, look, lat, lon}, look
  // what its pin and what hovering it say.
  const drawn = new Map();

  function forgetMarkers() {
    if (markers) markers.clear();
    drawn.clear();
  }

  // Draws the nodes again, touching only what changed: a node moved is
  // moved, one that looks otherwise drawn anew, one gone taken away. Most
  // often nothing changed for most of them, and hundreds are on the map.
  function drawMarkers() {
    if (linkAlone()) {
      forgetMarkers();
      return;
    }
    const kept = new Set();
    for (const node of visible()) {
      // The picked node and the radio's own over the rest.
      const z = node.selected ? 1000 : node.kind === "local" ? 500 : node.role ? 100 : 0;
      const shape = pin(node);
      const look = `${shape.html}|${z}|${node.short}|${node.name}|${node.heard}`;
      kept.add(node.num);
      const was = drawn.get(node.num);
      if (was && was.look === look) {
        if (was.lat !== node.lat || was.lon !== node.lon) {
          was.handle.move(node.lat, node.lon);
          was.lat = node.lat;
          was.lon = node.lon;
        }
        continue;
      }
      if (was) was.handle.remove();
      const handle = markers.marker(node.lat, node.lon, { ...shape, tooltip: tip(node), z });
      drawn.set(node.num, { handle, look, lat: node.lat, lon: node.lon });
    }
    for (const [num, was] of drawn) {
      if (!kept.has(num)) {
        was.handle.remove();
        drawn.delete(num);
      }
    }
  }

  const QUALITY_COLOR = {
    good: "--mc-route-good",
    fair: "--mc-route-fair",
    poor: "--mc-route-poor",
    unknown: "--mc-route-unknown",
  };

  // How far apart, in pixels, the way there and the way back run where they
  // go between the same nodes: each keeps to its right, as on a road.
  const ROUTE_SIDE = 4;

  // A stretch moved to the right of the way it goes, in pixels on the screen
  // as the map is now; with the angle it goes at, in degrees.
  function keepRight(on, from, to) {
    const a = on.toPoint(from[0], from[1]);
    const b = on.toPoint(to[0], to[1]);
    const length = Math.hypot(b.x - a.x, b.y - a.y) || 1;
    // The right of the way from a to b, on a screen whose y goes down: the
    // same at any zoom, as the way's angle on the screen is.
    const side = { x: (-(b.y - a.y) / length) * ROUTE_SIDE, y: ((b.x - a.x) / length) * ROUTE_SIDE };
    const angle = (Math.atan2(b.y - a.y, b.x - a.x) * 180) / Math.PI;
    // An engine that moves a line aside itself: the way as it is, moved as
    // it is drawn, at any zoom, all through the zoom's animation too.
    if (offsetting()) {
      return { from, to, angle, side, offset: ROUTE_SIDE };
    }
    const moved = (p) => {
      const at = on.toLatLon(p.x + side.x, p.y + side.y);
      return [at.lat, at.lon];
    };
    return { from: moved(a), to: moved(b), angle, side: { x: 0, y: 0 }, offset: 0 };
  }

  // Whether the map's engine moves a line aside itself, in pixels.
  const offsetting = () => !!(engineOpen && engines[engineOpen] && engines[engineOpen].offsets);

  // An arrowhead along a stretch, pointing the way it went: halfway, or as
  // far along as `at` says, 0 at its start and 1 at its end.
  function arrow(layer, stretch, fill, casing, at = 0.5) {
    const along = (i) => stretch.from[i] + (stretch.to[i] - stretch.from[i]) * at;
    layer.marker(along(0), along(1), {
      // Edged like the line it is on, to stand out on the map.
      html:
        `<svg class="mc-arrow" viewBox="0 0 22 22" style="transform:rotate(${stretch.angle}deg)">` +
        `<path d="M4 4 L19 11 L4 18 L8.5 11 Z" fill="${fill}" stroke="${casing}" stroke-width="2.5" stroke-linejoin="round" paint-order="stroke"/>` +
        `</svg>`,
      size: [22, 22],
      // Aside with its line, when the engine moves the line, not its way.
      anchor: [11 - (stretch.side?.x ?? 0), 11 - (stretch.side?.y ?? 0)],
      interactive: false,
    });
  }

  // Draws the route shown again: at every zoom, as the sides it keeps to are
  // a few pixels, whatever the scale.
  function drawRoute() {
    if (routeLayer) routeLayer.remove();
    routeLayer = null;
    if (!map || !shownRoute || linkAlone()) return;
    routeLayer = map.layer();
    // A wider band under each line, of the colour that stands apart from the
    // tiles (light on a dark map, dark on a light one), as road maps edge
    // their roads: the route reads on any terrain.
    const casing = color("--mc-route-casing");
    const draw = (segment, back) => {
      const stretch = keepRight(map, segment.from, segment.to);
      const fill = color(QUALITY_COLOR[segment.quality] || "--mc-route-unknown");
      routeLayer.line([stretch.from, stretch.to], {
        color: casing,
        weight: 7,
        opacity: 0.85,
        offset: stretch.offset,
      });
      routeLayer.line([stretch.from, stretch.to], {
        offset: stretch.offset,
        // The colour says how the hop was heard: grey across nodes that
        // could not be placed, as then it cannot be told.
        color: fill,
        weight: 3,
        // There, solid; back, dashed and a little lighter: always, as the
        // notice's key says.
        opacity: back ? 0.8 : 0.95,
        dash: back ? "8 6" : null,
      });
      arrow(routeLayer, stretch, fill, casing);
    };
    shownRoute.towards.forEach((segment) => draw(segment, false));
    shownRoute.back.forEach((segment) => draw(segment, true));
    for (const relay of shownRoute.relays) {
      routeLayer.ring(relay[0], relay[1], 11, { color: color("--mc-text"), weight: 2 });
    }
  }

  // A traced route, as JSON: {towards: [segment], back: [segment], relays:
  // [[lat, lon]]}, each segment {from: [lat, lon], to: [lat, lon], quality,
  // gap}, gap when nodes between its ends could not be placed. Or null, to
  // take the route off the map.
  function route(json) {
    if (!map) {
      pendingRoute = json;
      return;
    }
    if (routeLayer) routeLayer.remove();
    routeLayer = null;
    const drawn = json ? JSON.parse(json) : null;
    if (!drawn) {
      routeShown = null;
      if (shownRoute) {
        shownRoute = null;
        drawMarkers();
      }
      goBack();
      return;
    }
    shownRoute = drawn;
    drawMarkers();
    drawRoute();
    // A route shown for the first time: the popup goes out of its way, and
    // the view takes it all in, at once, clear of the notice above and the
    // legend below. Clicking the node brings the popup back.
    if (drawn.id !== routeShown) {
      routeShown = drawn.id;
      cardAway = true;
      showCard();
      const points = [...drawn.towards, ...drawn.back].flatMap((s) => [s.from, s.to]);
      if (points.length > 0) {
        // Another route in place of the first: back to before the first. A
        // map just opened on the route has no before: it stays, once the
        // route goes, where the route left it.
        if (!beforeRoute && placed) {
          beforeRoute = { centre: map.centre(), zoom: map.zoom() };
        }
        if (beforeRoute) {
          beforeRoute.routeZoom = Math.min(15, map.fitZoom(points, [80, 160]));
        }
        // Placed by the route: where the map was left for the radio, read
        // after, is not gone to over it. A map just opened jumps there: an
        // animation from the whole world says nothing.
        const animate = placed;
        placed = true;
        map.fit(points, {
          paddingTopLeft: [40, 80],
          paddingBottomRight: [40, 80],
          maxZoom: 15,
          animate,
        });
      }
    }
  }

  // The route gone: the map goes back to where it was before it, unless the
  // person zoomed meanwhile, and so chose where to look.
  function goBack() {
    const before = beforeRoute;
    beforeRoute = null;
    if (!before || map.zoom() !== before.routeZoom) return;
    map.setView(before.centre.lat, before.centre.lon, before.zoom);
  }

  // The route about to go for a reason that is not closing it, as another
  // node picked: the map stays where it is.
  function stay() {
    beforeRoute = null;
  }

  // Tells where the map is left, now: the area it shows, to show it all
  // again on any screen. Its centre within -180 and 180 of longitude, and no
  // wider or taller than the world, as one zoomed out shows it.
  function save() {
    saveTimer = null;
    if (!map || !moved) return;
    const bounds = map.bounds();
    const centre = map.centre();
    const shift = wrapLon(centre.lon) - centre.lon;
    const west = bounds.west + shift;
    const east = bounds.east + shift;
    const width = Math.min(east - west, 360);
    const middle = (west + east) / 2;
    moved(
      Math.max(bounds.south, -90),
      middle - width / 2,
      Math.min(bounds.north, 90),
      middle + width / 2,
    );
  }

  // Other nodes, of another radio: the view goes to them, as the first time.
  // Where the last one was left, if not kept yet, is kept now, for it.
  function reset() {
    if (saveTimer) {
      clearTimeout(saveTimer);
      save();
    }
    placed = false;
    savedView = undefined;
    touched = false;
    beforeRoute = null;
  }

  // Where the map was left for the radio, as JSON {south, west, north,
  // east}, or null if it never was.
  // Goes to an area, as asked: as JSON, {south, west, north, east}. Taken
  // as the person's own move: nothing places the map elsewhere after.
  function area(json) {
    if (!map) return;
    const { south, west, north, east } = JSON.parse(json);
    touched = true;
    const pad = 24;
    map.fit([[south, west], [north, east]], {
      paddingTopLeft: [pad, pad],
      paddingBottomRight: [pad, pad + coveredFoot()],
    });
  }

  // How much of the map's foot is under something over it, in pixels: the
  // radio link's sheet on a phone, or the legend. Only what spans across
  // the map, not what stands beside it, as the panel on a wide screen.
  const OVER_SHEET = ".link-panel";
  function coveredFoot() {
    if (!opened) return 0;
    const page = opened.target.closest(".map-page") || document;
    const area = opened.target.getBoundingClientRect();
    let foot = 0;
    for (const e of page.querySelectorAll(`${OVER_SHEET}, ${OVER_FOOT}`)) {
      const r = e.getBoundingClientRect();
      if (!r.width || !r.height) continue;
      if (r.left >= area.right || r.right <= area.left) continue;
      if (r.top <= area.top || r.top >= area.bottom) continue;
      foot = Math.max(foot, area.bottom - r.top);
    }
    return foot;
  }

  function view(json) {
    savedView = json ? JSON.parse(json) : null;
    place();
  }

  // The first view of a radio, once, with both where it was left read and
  // all of its nodes there: where it was left, or else its nodes. Not if the
  // person has moved the map meanwhile. It jumps there: an animation from
  // the last radio's place says nothing. The area left, all of it, at the
  // zoom it fits in on this screen, which may be another than it was left
  // on: a phone's shows less of it at the same zoom.
  function place() {
    if (!map || placed || touched || savedView === undefined || !shown.ready) return;
    if (savedView) {
      placed = true;
      const { south, west, north, east } = savedView;
      map.fit([[south, west], [north, east]], { animate: false });
    } else {
      placeAll();
    }
  }

  // Every node in sight: those on the route, while one is shown.
  function fitAll() {
    const list = visible();
    if (list.length === 0) return;
    map.fit(list.map((n) => [n.lat, n.lon]), { maxZoom: 15, padding: 32 });
  }

  // The first view of a radio's nodes: its own node, or all of them.
  function placeAll() {
    const list = shown.nodes;
    if (list.length === 0) return;
    placed = true;
    const local = list.find((n) => n.kind === "local");
    if (local) {
      map.setView(local.lat, local.lon, 11, false);
    } else {
      map.fit(list.map((n) => [n.lat, n.lon]), { maxZoom: 13, padding: 32, animate: false });
    }
  }

  // The button under the zoom's that takes in every node.
  function allControl() {
    const bar = element("div", "leaflet-bar mc-zoom-all");
    const button = element("a", "");
    bar.append(button);
    button.href = "#";
    button.setAttribute("role", "button");
    allButton = button;
    labelAll();
    button.addEventListener("click", (event) => {
      event.preventDefault();
      touched = true;
      fitAll();
    });
    return bar;
  }

  function labelAll() {
    labelZoom();
    if (!allButton || !shown.labels.all) return;
    allButton.title = shown.labels.all;
    allButton.setAttribute("aria-label", shown.labels.all);
  }

  // The zoom's buttons named in the interface's language: Leaflet's own
  // are in English, and the vector map's are named by their sign alone.
  function labelZoom() {
    if (!corner) return;
    for (const [selector, label] of [
      [".leaflet-control-zoom-in", shown.labels.zoom_in],
      [".leaflet-control-zoom-out", shown.labels.zoom_out],
    ]) {
      const button = corner.querySelector(selector);
      if (!button || !label) continue;
      button.title = label;
      button.setAttribute("aria-label", label);
    }
  }

  // What is over the map, a popup kept clear of: the buttons down its left,
  // pushing it right; the legend at its foot, pushing it up; the notices at
  // its top, pushing it down. Each only where it is level with the popup.
  const OVER_LEFT = ".leaflet-control-zoom, .mc-zoom-all, .map-menu-toggle, .map-age, .map-waypoints-toggle, .map-link-toggle";
  const OVER_FOOT = ".map-legend";
  const OVER_TOP = ".map-route-notice, .notice, .map-offline > *";
  // Room left about a popup, in pixels.
  const POPUP_MARGIN = 12;

  // A popup kept within the map and clear of what is over it, the map
  // panned as little as it takes, once it is drawn. Where it cannot be
  // clear of both its top and its foot, its top shows.
  function keepClear(popup) {
    requestAnimationFrame(() => {
      const shown = popup && popup.element();
      if (!map || !opened || !shown || !shown.isConnected) return;
      const page = opened.target.closest(".map-page") || document;
      const area = opened.target.getBoundingClientRect();
      const box = shown.getBoundingClientRect();
      const m = POPUP_MARGIN;
      const over = (query) =>
        [...page.querySelectorAll(query)]
          .map((e) => e.getBoundingClientRect())
          .filter((r) => r.width && r.height);
      const level = (r) => r.top < box.bottom + m && r.bottom > box.top - m;
      const above = (r) => r.left < box.right + m && r.right > box.left - m;
      let left = area.left + m;
      let right = area.right - m;
      let top = area.top + m;
      let bottom = area.bottom - m;
      for (const r of over(OVER_LEFT)) if (level(r)) left = Math.max(left, r.right + m);
      for (const r of over(OVER_FOOT)) if (above(r)) bottom = Math.min(bottom, r.top - m);
      for (const r of over(OVER_TOP)) if (above(r)) top = Math.max(top, r.bottom + m);
      let dx = 0;
      let dy = 0;
      if (box.left < left) dx = box.left - left;
      else if (box.right > right) dx = Math.min(box.right - right, box.left - left);
      if (box.top < top) dy = box.top - top;
      else if (box.bottom > bottom) dy = Math.min(box.bottom - bottom, box.top - top);
      if (dx || dy) map.panBy(dx, dy);
    });
  }

  // The element changed size: the map has to know.
  function resize() {
    if (map) map.resize();
  }

  // The small maps of the nodes' pages, apart from the one map: each where
  // a node is, still (nothing moves it but the page), with the circle of
  // how far it may be from there when it says. By their elements.
  const minis = new Map();

  // The small map on an element, made the first time: still, its tiles and
  // a layer for what is drawn on it.
  function smallMap(element) {
    let small = minis.get(element);
    if (!small) {
      // In quarters, so that the circle fills it, whatever its size.
      small = smallEngine.create(element, { still: true, zoomSnap: 0.25 });
      small.drawn = small.layer();
      minis.set(element, small);
    }
    return small;
  }

  // Draws a small map on an element, or draws it again: where (lat, lon),
  // how far it may be from there (radius, in metres, or none) and the
  // colour of its pin, as one of the interface's (pin); or, for a waypoint,
  // its emoji (icon), on its pin as the map draws it.
  function mini(element, json) {
    const at = JSON.parse(json);
    const small = smallMap(element);
    // Laid out first: placed by its circle, it has to know its size.
    requestAnimationFrame(() => {
      small.resize();
      small.drawn.clear();
      const track = at.track && at.track.points.length > 1 ? at.track : null;
      // Placed before the circle is drawn: a circle on a map not yet placed
      // has nothing to be placed by.
      if (track) {
        small.fit(
          track.points.map((p) => [p.lat, p.lon]),
          { padding: 16, maxZoom: 16, animate: false },
        );
        drawTrack(small.drawn, track, false);
      } else if (at.radius) {
        small.fit(circleBounds(at.lat, at.lon, at.radius), {
          padding: 12,
          maxZoom: 16,
          animate: false,
        });
        const primary = color("--mc-primary");
        small.drawn.circle(at.lat, at.lon, at.radius, {
          color: primary,
          weight: 1.5,
          fill: primary,
          fillOpacity: 0.12,
        });
      } else {
        small.setView(at.lat, at.lon, FOCUS_ZOOM, false);
      }
      if (at.icon) {
        small.drawn.marker(at.lat, at.lon, {
          html: waypointPin(at),
          size: [30, 30],
          anchor: [15, 15],
        });
        return;
      }
      small.drawn.ring(at.lat, at.lon, 7, {
        color: color("--mc-surface"),
        weight: 2,
        fill: color(at.pin),
        fillOpacity: 1,
      });
    });
  }

  // The way a message came, on a small map, as JSON: {points: [{lat, lon,
  // pin, gap}]}, in order from its sender's side to the radio, each with
  // the colour of its pin; gap on one reached across repeaters that could
  // not be placed, its stretch dashed.
  function miniRoute(element, json) {
    const drawn = JSON.parse(json);
    const small = smallMap(element);
    requestAnimationFrame(() => {
      small.resize();
      small.drawn.clear();
      const points = drawn.points.map((p) => [p.lat, p.lon]);
      if (points.length === 0) return;
      // Placed first: the arrowheads go at their angles on the screen.
      if (points.length === 1) {
        small.setView(points[0][0], points[0][1], FOCUS_ZOOM, false);
      } else {
        small.fit(points, { padding: 20, maxZoom: 15, animate: false });
      }
      // Each stretch drawn once, the way back over the way there where it
      // goes back between the same two nodes: one line, clearer on a small
      // map than two side by side.
      const key = (a, b) => `${a[0]},${a[1]}>${b[0]},${b[1]}`;
      const ways = new Set();
      for (let i = 1; i < points.length; i++) ways.add(key(points[i - 1], points[i]));
      const stretches = [];
      const lines = new Set();
      for (let i = 1; i < points.length; i++) {
        const [from, to] = [points[i - 1], points[i]];
        const a = small.toPoint(from[0], from[1]);
        const b = small.toPoint(to[0], to[1]);
        const angle = (Math.atan2(b.y - a.y, b.x - a.x) * 180) / Math.PI;
        const drawnBefore = lines.has(key(to, from));
        lines.add(key(from, to));
        stretches.push({
          from,
          to,
          angle,
          gap: drawn.points[i].gap,
          both: ways.has(key(to, from)),
          line: !drawnBefore,
        });
      }
      const casing = color("--mc-route-casing");
      for (const stretch of stretches.filter((s) => s.line)) {
        const line = [stretch.from, stretch.to];
        small.drawn.line(line, { color: casing, weight: 6, opacity: 0.85 });
        small.drawn.line(line, {
          color: color("--mc-primary"),
          weight: 3,
          dash: stretch.gap ? "6 6" : null,
        });
      }
      // A guessed one hollow, its ring dashed.
      drawn.points.forEach((p, i) => {
        small.drawn.ring(points[i][0], points[i][1], 6, {
          color: p.guess ? color(p.pin) : color("--mc-surface"),
          weight: 2,
          fill: color(p.pin),
          fillOpacity: p.guess ? 0.25 : 1,
          dash: p.guess ? "3 2" : null,
        });
      });
      // An arrowhead along each stretch, the way it went, where it is long
      // enough on the screen to hold one: halfway; or, on a line it goes
      // both ways along, each ahead towards where its way goes, so that the
      // two point apart, each to an end, not the one over the other.
      const fill = color("--mc-primary");
      for (const stretch of stretches) {
        const from = small.toPoint(stretch.from[0], stretch.from[1]);
        const to = small.toPoint(stretch.to[0], stretch.to[1]);
        if (Math.hypot(to.x - from.x, to.y - from.y) < (stretch.both ? 48 : 24)) continue;
        arrow(small.drawn, stretch, fill, casing, stretch.both ? 0.7 : 0.5);
      }
    });
  }

  // The small map on an element, gone with it.
  function miniClose(element) {
    const small = minis.get(element);
    if (small) {
      small.remove();
      minis.delete(element);
    }
  }

  // Maps to pick a place on, by the element each is drawn on.
  const pickers = new Map();

  // A map to pick a place on, as JSON: {lat, lon, zoom} where it looks
  // first, pin whether a pin starts there, and icon the pin's own drawing.
  // The pin is dragged, or put where the map is clicked, and moved(lat,
  // lon) told where it went.
  function picker(element, json, moved) {
    const engine = engines[engineName()];
    // Vector maps failing, as on the big map: the tiles instead.
    const fail = (error) => {
      console.warn("meshctl: no vector maps here", error);
      vectorFails();
      pickerOn(engines.png, element, json, moved);
    };
    const build = () => {
      try {
        pickerOn(engine, element, json, moved);
      } catch (error) {
        if (engine === engines.png) throw error;
        fail(error);
      }
    };
    if (engine.ready) engine.ready().then(build, fail);
    else build();
  }

  function pickerOn(engine, element, json, moved) {
    const at = JSON.parse(json);
    const picking = engine.create(element, { zoomSnap: 0.5 });
    const layer = picking.layer();
    let marker = null;
    const put = (lat, lon) => {
      if (marker) {
        marker.move(lat, lon);
        return;
      }
      marker = layer.marker(lat, lon, { ...placePin(at.icon), draggable: true, moved });
    };
    picking.on("click", (click) => {
      const lon = wrapLon(click.lon);
      put(click.lat, lon);
      moved(click.lat, lon);
    });
    picking.setView(at.lat, at.lon, at.zoom, false);
    if (at.pin) put(at.lat, at.lon);
    pickers.set(element, { map: picking, put });
    // Laid out by then, in a dialog that has just opened.
    requestAnimationFrame(() => picking.resize());
  }

  // Puts the pin of a map to pick on somewhere, and goes there.
  function pickerAt(element, lat, lon) {
    const picking = pickers.get(element);
    if (!picking) return;
    picking.put(lat, lon);
    picking.map.setView(lat, lon, Math.max(picking.map.zoom(), FOCUS_ZOOM + 2));
  }

  function pickerClose(element) {
    const picking = pickers.get(element);
    if (picking) {
      picking.map.remove();
      pickers.delete(element);
    }
  }

  // With no connection, a zone's place asked for with more detail than it
  // was downloaded with, as the map opens: it goes back to the zone's most
  // detailed zoom, which it has, rather than show nothing. Not once the
  // person has moved it, and not kept as where it was left: it is not
  // theirs.
  let lowering = false;
  window.addEventListener("meshctl-map-shallow", (event) => {
    const at = event.detail;
    if (!map || touched || lowering || !at) return;
    lowering = true;
    fetch("/api/v1/maps/zones", { headers: engines.vector.authorized() })
      .then((answer) => (answer.ok ? answer.json() : []))
      .then(
        (zones) => {
          lowering = false;
          if (!map || touched) return;
          // The tile's middle, and the zones with less detail there.
          const n = 2 ** at.z;
          const lon = ((at.x + 0.5) / n) * 360 - 180;
          const lat = (Math.atan(Math.sinh(Math.PI * (1 - (2 * (at.y + 0.5)) / n))) * 180) / Math.PI;
          const reached = zones
            .filter((z) => z.reached_zoom != null && z.reached_zoom < at.z)
            .filter(({ area: a }) => lat >= a.south && lat <= a.north && lon >= a.west && lon <= a.east)
            .map((z) => z.reached_zoom);
          if (!reached.length) return;
          // In the zoom map.js speaks, one more than the vector map's,
          // whose tiles are as large as two of the others'.
          const zoom = Math.max(...reached) + 1;
          if (map.zoom() <= zoom) return;
          const c = map.centre();
          map.setView(c.lat, c.lon, zoom, false);
        },
        () => (lowering = false),
      );
  });

  // Maps to draw a zone of maps on, to download, by the element each is
  // drawn on: nothing else on them, but for their zoom.
  const zoneMaps = new Map();

  // A map to draw a zone on, point by point where it is clicked; the first
  // clicked again, with three at least, closes it, and its points are then
  // dragged. Where it looks first, as JSON {south, west, north, east}, or
  // null for the whole world; changed(json) told of its points as they
  // change, as JSON {points: [[lon, lat]…], closed}. Vector if it can, as
  // the zones' maps are.
  function zoneMap(element, json, changed) {
    const engine = engines[vectorFailed ? "png" : "vector"];
    const build = (chosen) => {
      if (!element.isConnected) return;
      const drawing = chosen.create(element, { zoomSnap: 0.5, doubleClickZoom: false });
      // As tall as what is under it leaves it, on a phone.
      const sized = new ResizeObserver(() => drawing.resize());
      sized.observe(element);
      // Its sides under its points.
      const sides = drawing.layer();
      const state = { map: drawing, sides, layer: drawing.layer(), points: [], closed: false, changed, sized };
      zoneMaps.set(element, state);
      drawing.on("click", (click) => {
        if (state.closed) return;
        state.points.push([click.lat, wrapLon(click.lon)]);
        drawZonePoints(state);
      });
      const area = json ? JSON.parse(json) : null;
      if (area) {
        drawing.fit([[area.south, area.west], [area.north, area.east]], { animate: false, padding: 24 });
      } else {
        drawing.setView(30, 0, 2, false);
      }
      // Laid out by then, in what has just opened.
      requestAnimationFrame(() => drawing.resize());
    };
    const fail = (error) => {
      console.warn("meshctl: no vector maps here", error);
      vectorFails();
      build(engines.png);
    };
    if (engine.ready) {
      engine.ready().then(() => {
        try {
          build(engine);
        } catch (error) {
          fail(error);
        }
      }, fail);
    } else {
      build(engine);
    }
  }

  // A zone's sides, drawn again as a point is dragged.
  function drawZoneSides(state) {
    const { sides, points, closed } = state;
    state.shape = null;
    sides.clear();
    const primary = color("--mc-primary");
    if (closed) {
      state.shape = sides.polygon(points, {
        color: primary,
        weight: 3,
        opacity: 0.9,
        fill: primary,
        fillOpacity: 0.15,
      });
    } else if (points.length > 1) {
      sides.line(points, { color: primary, weight: 3, opacity: 0.9, dash: "6 6" });
    }
  }

  function drawZonePoints(state) {
    const { layer, points, closed } = state;
    layer.clear();
    drawZoneSides(state);
    points.forEach(([lat, lon], i) => {
      // The first, once it can close the zone, says so.
      const closer = i === 0 && !closed && points.length >= 3;
      layer.marker(lat, lon, {
        html: `<span class="mc-zone-point${closer ? " closer" : ""}${closed ? " movable" : ""}"></span>`,
        size: [22, 22],
        anchor: [11, 11],
        z: 100,
        draggable: closed,
        dragging: closed
          ? (draggedLat, draggedLon) => {
              points[i] = [draggedLat, draggedLon];
              if (state.shape) state.shape.reshape(points);
            }
          : undefined,
        // Let go, where it is already: the zone only told of it.
        moved: closed
          ? (movedLat, movedLon) => {
              points[i] = [movedLat, movedLon];
              if (state.shape) state.shape.reshape(points);
              tellZone(state);
            }
          : undefined,
        // A click on a point is its own, never a point more there.
        click: () => {
          if (!closer) return;
          state.closed = true;
          drawZonePoints(state);
        },
      });
    });
    tellZone(state);
  }

  // Who drew a zone told of its points.
  function tellZone(state) {
    const { points, closed } = state;
    state.changed(JSON.stringify({ points: points.map(([lat, lon]) => [lon, lat]), closed }));
  }

  // The last point put taken away, while the zone is open.
  function zoneMapUndo(element) {
    const state = zoneMaps.get(element);
    if (!state || state.closed || !state.points.length) return;
    state.points.pop();
    drawZonePoints(state);
  }

  // The zone drawn again from the start.
  function zoneMapClear(element) {
    const state = zoneMaps.get(element);
    if (!state) return;
    state.points = [];
    state.closed = false;
    drawZonePoints(state);
  }

  function zoneMapClose(element) {
    const state = zoneMaps.get(element);
    if (state) {
      state.sized.disconnect();
      state.map.remove();
      zoneMaps.delete(element);
    }
  }

  return {
    open, close, nodes, pickedFacts, tracks, waypoints, focusWaypoint, bounds, focus, route, stay, reset, resize, view, mini, miniRoute,
    miniClose, picker, pickerAt, pickerClose, spot, vectorWorks, link, clicks, coverages, area,
    zoneMap, zoneMapUndo, zoneMapClear, zoneMapClose,
    vectorFailed: () => vectorFailed,
  };
})();
