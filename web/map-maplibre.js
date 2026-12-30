// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

// The maps' other engine, with MapLibre and OpenFreeMap's vector styles,
// made from OpenStreetMap's data: sharp at any zoom. It answers what
// map-leaflet.js does, as that file says, and one more: ready(), a promise
// of MapLibre loaded, which it is the first time a map is wanted.
//
// Zooms are given and told as Leaflet's, of tiles 256 pixels wide: MapLibre
// counts one less for the same scale, its tiles being of 512.
//
// Never with OpenStreetMap's own tiles, which MapLibre draws blurred: those
// are the other engine's.
window.meshctlMapLibre = (() => {
  const LIBRARY = "/maplibre-gl-6.18.0/dist/maplibre-gl.mjs";
  const OPENFREEMAP = "https://tiles.openfreemap.org/styles/";
  // All of OpenFreeMap's is asked for through the daemon, which keeps it
  // for when the Internet is not there: its addresses, in the styles as
  // they come, turned into the daemon's as each is asked for.
  const UPSTREAM = "https://tiles.openfreemap.org/";
  const THROUGH = "/api/v1/maps/openfreemap/";
  let ml = null;

  // What the daemon asks of every request: its token, if one was given.
  function authorized() {
    const token = localStorage.getItem("meshctl.token");
    return token ? { "x-meshctl-token": token } : {};
  }

  // A request of the map's, through the daemon if it is OpenFreeMap's.
  function through(url) {
    if (!url.startsWith(UPSTREAM)) return { url };
    return {
      url: location.origin + THROUGH + url.slice(UPSTREAM.length),
      headers: authorized(),
    };
  }
  let loading = null;

  // MapLibre, loaded once, as it is first wanted.
  function ready() {
    if (!loading) {
      loading = import(LIBRARY).then((library) => {
        ml = library;
      });
    }
    return loading;
  }

  // Whether this browser can draw it: MapLibre wants WebGL 2. Tried once,
  // the first time a vector map is wanted, on a canvas of its own, let go
  // at once.
  let able;
  function supported() {
    if (able === undefined) {
      try {
        const gl = document.createElement("canvas").getContext("webgl2");
        able = !!gl;
        if (gl) gl.getExtension("WEBGL_lose_context")?.loseContext();
      } catch (_) {
        able = false;
      }
    }
    return able;
  }

  // Whether the maps are dark: as asked for, or following the interface's
  // theme, given or the system's.
  function dark() {
    const root = document.documentElement;
    const map = root.getAttribute("data-map-theme");
    if (map) return map === "dark";
    const theme = root.getAttribute("data-theme");
    if (theme) return theme === "dark";
    return matchMedia("(prefers-color-scheme: dark)").matches;
  }

  // The style, as the preferences say: detailed, Liberty, or Fiord on a
  // dark map; vivid, Bright, made dark on a dark map, as it has no dark of
  // its own; plain, Positron, or Dark. As a key, its address and whether it
  // is made dark.
  function styleUrl() {
    const colors = document.documentElement.getAttribute("data-map-colors");
    const night = dark();
    if (colors === "vivid") return OPENFREEMAP + (night ? "bright#dark" : "bright");
    if (colors === "gray") return OPENFREEMAP + (night ? "dark" : "positron");
    return OPENFREEMAP + (night ? "fiord" : "liberty");
  }

  // A style to load: its address, and whether its colours are made dark.
  function loaded(key) {
    const [url, how] = key.split("#");
    return { url, darkened: how === "dark" };
  }

  // A colour made dark as OpenStreetMap's tiles are, by the very filter
  // they go through: invert(1) hue-rotate(180deg) brightness(0.85)
  // saturate(0.75). Any colour CSS reads; none, anything else.
  const painter = document.createElement("canvas").getContext("2d");
  function darkened(css) {
    if (typeof css !== "string" || !/^(#|rgb|hsl)/.test(css)) return null;
    painter.fillStyle = "#010203";
    painter.fillStyle = css;
    const read = painter.fillStyle;
    if (read === "#010203" && css.toLowerCase() !== "#010203") return null;
    let r;
    let g;
    let b;
    let a = 1;
    if (read.startsWith("#")) {
      [r, g, b] = [1, 3, 5].map((i) => parseInt(read.slice(i, i + 2), 16));
    } else {
      const parts = read.match(/[\d.]+/g).map(Number);
      [r, g, b] = parts;
      if (parts.length > 3) a = parts[3];
    }
    // Inverted, and its hue turned half round.
    [r, g, b] = [255 - r, 255 - g, 255 - b];
    [r, g, b] = [
      -0.574 * r + 1.43 * g + 0.144 * b,
      0.426 * r + 0.43 * g + 0.144 * b,
      0.426 * r + 1.43 * g - 0.856 * b,
    ].map((v) => Math.min(255, Math.max(0, v)));
    // Dimmed, and less saturated.
    [r, g, b] = [r, g, b].map((v) => v * 0.85);
    const s = 0.75;
    [r, g, b] = [
      (0.213 + 0.787 * s) * r + (0.715 - 0.715 * s) * g + (0.072 - 0.072 * s) * b,
      (0.213 - 0.213 * s) * r + (0.715 + 0.285 * s) * g + (0.072 - 0.072 * s) * b,
      (0.213 - 0.213 * s) * r + (0.715 - 0.715 * s) * g + (0.072 + 0.928 * s) * b,
    ].map((v) => Math.round(Math.min(255, Math.max(0, v))));
    return `rgba(${r}, ${g}, ${b}, ${a})`;
  }

  // Every colour of a paint's value made dark, within expressions too.
  function darkenAll(value) {
    if (Array.isArray(value)) return value.map(darkenAll);
    return darkened(value) ?? value;
  }

  // A style's filters, made quiet: OpenFreeMap's shields ask whether a
  // road's reference is short, of roads that may have none, and MapLibre
  // warns of each; one with none is taken as long, which it leaves out as
  // well, warning of nothing.
  function quiet(expression) {
    if (!Array.isArray(expression)) return expression;
    if (expression.length === 2 && expression[0] === "get" && expression[1] === "ref_length") {
      return ["coalesce", expression, 99];
    }
    return expression.map(quiet);
  }

  function tidy(_before, style) {
    for (const layer of style.layers || []) {
      if (layer.filter) layer.filter = quiet(layer.filter);
    }
    return style;
  }

  // The same, and its colours made dark.
  function tidyDark(before, style) {
    tidy(before, style);
    for (const layer of style.layers || []) {
      for (const [name, value] of Object.entries(layer.paint || {})) {
        if (name.endsWith("color")) layer.paint[name] = darkenAll(value);
      }
    }
    return style;
  }

  // Gives a map a style, by its key, made quiet, and dark if it is to be.
  function styled(map, key) {
    const { url, darkened: dim } = loaded(key);
    map.setStyle(url, { transformStyle: dim ? tidyDark : tidy });
  }

  // An image a style asks for that its sprite has not: given as nothing,
  // which is what is drawn of it anyway, rather than warned of.
  const NOTHING = { width: 1, height: 1, data: new Uint8Array(4) };

  const lngLat = (lat, lon) => [lon, lat];

  // The area that holds places given as [lat, lon], or [[south, west],
  // [north, east]].
  function boundsOf(points) {
    const bounds = new ml.LngLatBounds();
    for (const [lat, lon] of points) bounds.extend([lon, lat]);
    return bounds;
  }

  // Padding as MapLibre takes it, from Leaflet's: the same on every side, or
  // [x, y] on each, or top left and bottom right apart.
  function paddingOf(o) {
    const all = (p) => (Array.isArray(p) ? p : [p || 0, p || 0]);
    if (o.paddingTopLeft || o.paddingBottomRight) {
      const [left, top] = all(o.paddingTopLeft);
      const [right, bottom] = all(o.paddingBottomRight);
      return { top, bottom, left, right };
    }
    const [x, y] = all(o.padding);
    return { top: y, bottom: y, left: x, right: x };
  }

  // A circle on the ground as a polygon: its radius in metres.
  function circlePolygon(lat, lon, metres) {
    const points = [];
    const dLat = metres / 111320;
    const dLon = metres / (111320 * Math.max(Math.cos((lat * Math.PI) / 180), 0.01));
    for (let i = 0; i <= 64; i++) {
      const a = (i / 64) * 2 * Math.PI;
      points.push([lon + dLon * Math.cos(a), lat + dLat * Math.sin(a)]);
    }
    return points;
  }

  // A dash as Leaflet takes it ("8 6", in pixels) as MapLibre does, in
  // widths of the line.
  const dashOf = (dash, weight) =>
    dash ? dash.split(/[ ,]+/).map((n) => Number(n) / (weight || 1)) : null;

  let next = 0;

  // A vector map being opened, noted on this device until it is drawn
  // whole, or closed: a graphics driver that brings the whole app down as
  // it draws, as on some phones, leaves it noted, and the next start, told
  // so, draws no vector maps here again. Of this device alone, not a
  // preference: kept by the browser, not the daemon.
  const OPENING = "meshctl-vector-opening";
  function opening(on) {
    try {
      if (on) localStorage.setItem(OPENING, "1");
      else localStorage.removeItem(OPENING);
    } catch (_) {
      // Nothing kept: nothing told either.
    }
  }

  function create(element, options = {}) {
    const still = !!options.still;
    const classes = element.className;
    let map;
    opening(true);
    try {
      map = new ml.Map({
        container: element,
        center: [0, 20],
        zoom: 1,
        transformRequest: through,
        attributionControl: false,
        dragRotate: false,
        pitchWithRotate: false,
        touchPitch: false,
        maxPitch: 0,
        interactive: !still,
      });
    } catch (error) {
      // No WebGL after all: the element as it was, for the other engine.
      opening(false);
      element.replaceChildren();
      element.className = classes;
      able = false;
      throw error;
    }
    map.once("idle", () => opening(false));
    // Given apart, to be made quiet.
    styled(map, styleUrl());
    if (map.touchZoomRotate) map.touchZoomRotate.disableRotation();
    if (map.keyboard) map.keyboard.disableRotation();
    // Off where a click does something of its own, each of two.
    if (options.doubleClickZoom === false && map.doubleClickZoom) map.doubleClickZoom.disable();
    map.setMissingStyleImageResolver((id) => {
      if (!map.hasImage(id)) map.addImage(id, NOTHING);
    });
    // No connection, and not kept from before: the panel says so. Or a
    // zone downloaded with less detail than shown, which the map shows
    // instead, as the daemon says: the panel says that.
    map.on("error", (event) => {
      const error = event.error;
      if (!error || error.status !== 504) return;
      // The tile asked for, for the map to go where the zone has it.
      const tile = /\/(\d+)\/(\d+)\/(\d+)\.pbf/.exec(error.url || "");
      const detail = tile ? { z: Number(tile[1]), x: Number(tile[2]), y: Number(tile[3]) } : null;
      const tell = (code) =>
        window.dispatchEvent(
          code === "map_zone_shallow"
            ? new CustomEvent("meshctl-map-shallow", { detail })
            : new Event("meshctl-map-missing"),
        );
      if (!error.body || typeof error.body.text !== "function") {
        tell(null);
        return;
      }
      error.body.text().then(
        (text) => {
          let code = null;
          try {
            code = JSON.parse(text).error;
          } catch {
            // Not the daemon's.
          }
          tell(code);
        },
        () => tell(null),
      );
    });
    map.addControl(new ml.AttributionControl({ compact: false }), "bottom-right");
    if (!still && options.zoomControl !== false) map.addControl(zoomControl(map), "top-left");
    anchored(map);
    return wrap(map, element);
  }

  // Its top left kept where it is as its size changes, as Leaflet's is,
  // rather than its centre, which MapLibre keeps: a size that changes and
  // changes back, as Firefox's window does by a bar's height as its tab is
  // hidden and shown, moves nothing shown. Half the change, panned back.
  function anchored(map) {
    const canvas = map.getContainer();
    let width = canvas.clientWidth;
    let height = canvas.clientHeight;
    map.on("resize", () => {
      const sized = width && height;
      const dx = canvas.clientWidth - width;
      const dy = canvas.clientHeight - height;
      width = canvas.clientWidth;
      height = canvas.clientHeight;
      // Not from nothing, or to it, as hidden: there was nothing to keep.
      if ((dx || dy) && sized && width && height) map.panBy([dx / 2, dy / 2], { animate: false });
    });
  }

  // The zoom's buttons, as Leaflet's are, to look the same whichever draws.
  function zoomControl(map) {
    return {
      onAdd() {
        const bar = document.createElement("div");
        bar.className = "maplibregl-ctrl leaflet-bar leaflet-control-zoom";
        for (const [className, text, step] of [
          ["leaflet-control-zoom-in", "+", 1],
          ["leaflet-control-zoom-out", "−", -1],
        ]) {
          const button = document.createElement("a");
          button.className = className;
          button.href = "#";
          button.setAttribute("role", "button");
          button.textContent = text;
          button.addEventListener("click", (event) => {
            event.preventDefault();
            event.stopPropagation();
            map.easeTo({ zoom: map.getZoom() + step, duration: 250 });
          });
          bar.append(button);
        }
        return bar;
      },
      onRemove() {},
    };
  }

  function wrap(map, element) {
    const handlers = { click: [], contextmenu: [], moveend: [], zoomstart: [], zoomend: [], keydown: [], popupclose: [] };
    const fire = (name, value) => handlers[name].forEach((h) => h(value));
    // What a click on a marker, or a touch, is to the map: its point.
    const clicked = (x, y, event) => {
      const at = map.unproject([x, y]);
      return { x, y, lat: at.lat, lon: at.lng, event };
    };
    // A click a marker took for the map, not to be taken twice.
    let lastMarkerClick = 0;
    map.on("click", (e) => {
      if (performance.now() - lastMarkerClick < 400) return;
      fire("click", clicked(e.point.x, e.point.y, e.originalEvent));
    });
    map.on("contextmenu", (e) => fire("contextmenu", clicked(e.point.x, e.point.y, e.originalEvent)));
    map.on("moveend", () => fire("moveend"));
    map.on("zoomstart", () => fire("zoomstart"));
    map.on("zoomend", () => fire("zoomend"));
    element.addEventListener("keydown", (event) => fire("keydown", event));

    // What the groups drew, to draw again as the style changes, which takes
    // every layer of its own away. Whether the style is there to draw on:
    // not while it is being loaded, but while its tiles are.
    const groups = new Set();
    let styleReady = false;
    let url = styleUrl();
    const styled = () => styleReady;
    map.on("style.load", () => {
      styleReady = true;
      groups.forEach((g) => g.redraw());
    });

    // One popup at a time, as Leaflet has it.
    let popupNow = null;

    const self = {
      // The style again, if the preferences or the system's theme changed it.
      restyle: () => {
        const now = styleUrl();
        if (now === url) return;
        url = now;
        styleReady = false;
        styled(map, now);
      },
      remove: () => {
        opening(false);
        map.remove();
      },
      resize: () => map.resize(),
      setView: (lat, lon, zoom, animate = true) =>
        map[animate ? "easeTo" : "jumpTo"]({ center: lngLat(lat, lon), zoom: zoom - 1 }),
      zoom: () => map.getZoom() + 1,
      centre: () => {
        const c = map.getCenter();
        return { lat: c.lat, lon: c.lng };
      },
      bounds: () => {
        const b = map.getBounds();
        return { south: b.getSouth(), west: b.getWest(), north: b.getNorth(), east: b.getEast() };
      },
      size: () => ({ x: element.clientWidth, y: element.clientHeight }),
      fit: (points, o = {}) => {
        const options = {
          padding: paddingOf(o),
          animate: o.animate !== false,
        };
        if (o.maxZoom !== undefined) options.maxZoom = o.maxZoom - 1;
        if (o.fly) options.duration = (o.duration || 0.5) * 1000;
        try {
          map.fitBounds(boundsOf(points), options);
        } catch (_) {
          // Padding wider than the map, as while it is laid out.
        }
      },
      fitZoom: (points, padding) => {
        const [x, y] = Array.isArray(padding) ? padding : [padding || 0, padding || 0];
        const camera = map.cameraForBounds(boundsOf(points), {
          padding: { top: y / 2, bottom: y / 2, left: x / 2, right: x / 2 },
        });
        return camera ? camera.zoom + 1 : map.getZoom() + 1;
      },
      panBy: (dx, dy) => map.panBy([dx, dy], { duration: 250 }),
      toPoint: (lat, lon) => map.project(lngLat(lat, lon)),
      toLatLon: (x, y) => {
        const at = map.unproject([x, y]);
        return { lat: at.lat, lon: at.lng };
      },
      on: (name, handler) => handlers[name] && handlers[name].push(handler),
      popup: (lat, lon, content, o = {}) => {
        if (popupNow) popupNow.close();
        const popup = new ml.Popup({
          className: o.className,
          closeButton: o.closeButton !== false,
          closeOnClick: true,
          focusAfterOpen: false,
          maxWidth: o.maxWidth ? `${o.maxWidth}px` : "none",
          offset: o.offset ? [o.offset[0], o.offset[1]] : 0,
        })
          .setLngLat(lngLat(lat, lon))
          .setDOMContent(content)
          .addTo(map);
        const body = popup.getElement().querySelector(".maplibregl-popup-content");
        if (o.maxHeight && body) {
          body.style.maxHeight = `${o.maxHeight}px`;
          body.style.overflowY = "auto";
        }
        const handle = {
          content: () => content,
          at: () => {
            const at = popup.getLngLat();
            return { lat: at.lat, lon: at.lng };
          },
          move: (lat, lon) => popup.setLngLat(lngLat(lat, lon)),
          reposition: () => {},
          element: () => popup.getElement(),
          close: () => popup.remove(),
        };
        popup.on("close", () => {
          if (popupNow === handle) popupNow = null;
          fire("popupclose", handle);
        });
        popupNow = handle;
        return handle;
      },
      closePopup: (handle) => {
        if (handle) handle.close();
        else if (popupNow) popupNow.close();
      },
      control: (bar, position = "topleft") => {
        bar.classList.add("maplibregl-ctrl");
        // Clicks on it are its own, not the map's.
        bar.addEventListener("click", (event) => event.stopPropagation());
        map.addControl(
          { onAdd: () => bar, onRemove: () => bar.remove() },
          position === "topleft" ? "top-left" : position,
        );
      },
      stop: (event) => {
        event.stopPropagation();
        event.preventDefault();
      },
      layer: () => {
        const g = group(map, styled, () => {
          lastMarkerClick = performance.now();
        }, (x, y, event) => fire("click", clicked(x, y, event)));
        groups.add(g);
        return g;
      },
    };
    return self;
  }

  // What is drawn on a group: markers of the page's own elements, and lines,
  // rings and areas, each a layer of its own, drawn again as the style
  // changes. A click on a marker that takes none goes to the map, as on
  // Leaflet's: told by `clickMap`, its point within the map.
  function group(map, styled, markerClicked, clickMap) {
    const id = `mc-${next++}`;
    let shapes = [];
    const markers = new Set();
    let count = 0;

    const addShape = (shape) => {
      if (!styled()) return;
      map.addSource(shape.id, shape.source || { type: "geojson", data: shape.data });
      // An image under every line of ours, over the map's own.
      const under = shape.under
        ? map.getStyle().layers.find((l) => l.id.startsWith("mc-") && l.type !== "raster")?.id
        : undefined;
      for (const layer of shape.layers) map.addLayer({ ...layer, source: shape.id }, under);
    };
    const removeShape = (shape) => {
      for (const layer of shape.layers) if (map.getLayer(layer.id)) map.removeLayer(layer.id);
      if (map.getSource(shape.id)) map.removeSource(shape.id);
    };
    const keep = (shape) => {
      shapes.push(shape);
      addShape(shape);
    };

    // A line's or an area's edge, as its style says.
    const lineLayer = (layerId, style, filter) => {
      const paint = {
        "line-color": style.color,
        "line-width": style.weight ?? 3,
        "line-opacity": style.opacity ?? 1,
      };
      const dash = dashOf(style.dash, style.weight);
      if (dash) paint["line-dasharray"] = dash;
      // So many pixels to the right of its way, at any zoom.
      if (style.offset) paint["line-offset"] = style.offset;
      const layer = {
        id: layerId,
        type: "line",
        layout: { "line-cap": style.cap || "round", "line-join": "round" },
        paint,
      };
      if (filter) layer.filter = filter;
      return layer;
    };
    const area = (ring, style) => {
      const shapeId = `${id}-${count++}`;
      const layers = [];
      if (style.fill) {
        layers.push({
          id: `${shapeId}-fill`,
          type: "fill",
          paint: { "fill-color": style.fill, "fill-opacity": style.fillOpacity ?? 0.2 },
        });
      }
      layers.push(lineLayer(`${shapeId}-line`, style));
      keep({
        id: shapeId,
        data: { type: "Feature", geometry: { type: "Polygon", coordinates: [ring] } },
        layers,
      });
      return shapes[shapes.length - 1];
    };

    return {
      redraw: () => shapes.forEach(addShape),
      marker: (lat, lon, o) => {
        const holder = document.createElement("div");
        holder.innerHTML = o.html;
        holder.style.width = `${o.size[0]}px`;
        holder.style.height = `${o.size[1]}px`;
        if (o.z > 0) holder.style.zIndex = String(1000 + o.z);
        if (o.interactive === false && !o.draggable) holder.style.pointerEvents = "none";
        const marker = new ml.Marker({
          element: holder,
          anchor: "top-left",
          offset: [-o.anchor[0], -o.anchor[1]],
          draggable: !!o.draggable,
        })
          .setLngLat(lngLat(lat, lon))
          .addTo(map);
        // Under every other marker, as Leaflet puts it: first after the map
        // itself, the markers drawn in the order they stand in the page.
        if (o.z < 0) {
          const canvas = map.getCanvas();
          if (canvas.parentElement === holder.parentElement) canvas.after(holder);
        }
        // What hovering it says, over it.
        let tip = null;
        if (o.tooltip) {
          holder.addEventListener("mouseenter", () => {
            const at = marker.getLngLat();
            tip = new ml.Popup({
              className: "mc-tip",
              closeButton: false,
              closeOnClick: false,
              focusAfterOpen: false,
              anchor: "bottom",
              maxWidth: "none",
              offset: o.tooltipAnchor ? -o.tooltipAnchor[1] + 4 : 8,
            })
              .setLngLat(at)
              .setDOMContent(o.tooltip)
              .addTo(map);
          });
          holder.addEventListener("mouseleave", () => {
            if (tip) tip.remove();
            tip = null;
          });
        }
        // Where it is as it is dragged, to follow it.
        if (o.dragging) {
          marker.on("drag", () => {
            const at = marker.getLngLat();
            o.dragging(at.lat, at.lng);
          });
        }
        if (o.moved) {
          marker.on("dragend", () => {
            const at = marker.getLngLat().wrap();
            o.moved(at.lat, at.lng);
          });
        }
        if (o.interactive !== false && !o.draggable) {
          holder.addEventListener("click", (event) => {
            event.stopPropagation();
            markerClicked();
            // What hovering said goes as it is clicked, as on Leaflet's: a
            // finger's tap hovers it, and never leaves.
            if (tip) tip.remove();
            tip = null;
            if (o.click) {
              o.click();
              return;
            }
            const box = map.getContainer().getBoundingClientRect();
            clickMap(event.clientX - box.left, event.clientY - box.top, event);
          });
        }
        const handle = {
          move: (lat, lon) => marker.setLngLat(lngLat(lat, lon)),
          remove: () => {
            if (tip) tip.remove();
            marker.remove();
            markers.delete(handle);
          },
        };
        markers.add(handle);
        return handle;
      },
      line: (points, style) => {
        const shapeId = `${id}-${count++}`;
        keep({
          id: shapeId,
          data: {
            type: "Feature",
            geometry: { type: "LineString", coordinates: points.map(([lat, lon]) => [lon, lat]) },
          },
          layers: [lineLayer(`${shapeId}-line`, style)],
        });
      },
      ring: (lat, lon, pixels, style) => {
        const shapeId = `${id}-${count++}`;
        keep({
          id: shapeId,
          data: { type: "Feature", geometry: { type: "Point", coordinates: lngLat(lat, lon) } },
          layers: [
            {
              id: `${shapeId}-ring`,
              type: "circle",
              paint: {
                "circle-radius": pixels,
                "circle-color": style.fill || "#000000",
                "circle-opacity": style.fill ? (style.fillOpacity ?? 0.2) : 0,
                "circle-stroke-color": style.color,
                "circle-stroke-width": style.weight ?? 2,
                "circle-stroke-opacity": style.opacity ?? 1,
              },
            },
          ],
        });
      },
      circle: (lat, lon, metres, style) => area(circlePolygon(lat, lon, metres), style),
      // Its points changed in place, as one is dragged: neither taken away
      // nor drawn anew, which would show the map without it for a moment.
      polygon: (points, style) => {
        const ringOf = (all) => [...all, all[0]].map(([lat, lon]) => [lon, lat]);
        const shape = area(ringOf(points), style);
        return {
          reshape: (moved) => {
            shape.data = { type: "Feature", geometry: { type: "Polygon", coordinates: [ringOf(moved)] } };
            const source = map.getSource(shape.id);
            if (source) source.setData(shape.data);
          },
        };
      },
      rect: ([[south, west], [north, east]], style) =>
        area(
          [
            [west, south],
            [east, south],
            [east, north],
            [west, north],
            [west, south],
          ],
          style,
        ),
      image: (url, [[south, west], [north, east]], opacity) => {
        const shapeId = `${id}-${count++}`;
        keep({
          id: shapeId,
          source: {
            type: "image",
            url,
            coordinates: [
              [west, north],
              [east, north],
              [east, south],
              [west, south],
            ],
          },
          under: true,
          layers: [
            {
              id: `${shapeId}-image`,
              type: "raster",
              paint: { "raster-opacity": opacity ?? 1, "raster-fade-duration": 0 },
            },
          ],
        });
      },
      clear: () => {
        shapes.forEach(removeShape);
        shapes = [];
        // Each takes itself out of the set as it goes.
        markers.forEach((m) => m.remove());
      },
      remove: () => {
        shapes.forEach(removeShape);
        shapes = [];
        markers.forEach((m) => m.remove());
      },
    };
  }

  // offsets: a line's style may say how many pixels to the right of its
  // way it goes, which holds at any zoom, as it changes too.
  return { ready, supported, create, authorized, offsets: true };
})();
