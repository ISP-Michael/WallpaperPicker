import QtQuick
import Quickshell
import Quickshell.Io
import Quickshell.Wayland
import Qt.labs.folderlistmodel

ShellRoot {
  id: root

  Config { id: cfg }

  IpcHandler {
    target: "wallpaper-picker"

    function open() {
      root.showPicker();
    }

    function close() {
      root.closePicker();
    }

    function toggle() {
      if (root.pickerVisible)
        root.closePicker();
      else
        root.showPicker();
    }

    function ping() {
      return true;
    }
  }

  // ── Theme ─────────────────────────────────────────────────────────────────
  // Noctalia renders the active wallpaper palette here through a user
  // template. If it is missing, the fallback colours keep the picker usable.

  FileView {
    id: paletteFile
    path: (Quickshell.env("HOME") || "") + "/.config/noctalia/palettes/current.json"
    blockLoading: true
    watchChanges: true
    printErrors: false
    onFileChanged: paletteFile.reload()
  }

  readonly property var palette: {
    try {
      const doc = JSON.parse(paletteFile.text());
      return doc.dark || doc.light || {};
    } catch (e) {
      return {};
    }
  }

  FileView {
    id: noctaliaSettings
    path: (Quickshell.env("HOME") || "") + "/.local/state/noctalia/settings.toml"
    blockLoading: true
    watchChanges: true
    printErrors: false
    onFileChanged: {
      noctaliaSettings.reload();
      root.refreshCurrentWallpaper();
    }
  }

  function readCurrentWallpaper() {
    const text = noctaliaSettings.text();
    let match = text.match(/\[wallpaper\.last\]\s*\n\s*path\s*=\s*"([^"]+)"/);
    if (!match)
      match = text.match(/\[wallpaper\.default\]\s*\n\s*path\s*=\s*"([^"]+)"/);
    return match ? match[1] : "";
  }

  function markCurrentWallpaper(value) {
    for (let i = 0; i < carouselModel.count; i++) {
      if (carouselModel.get(i).path === value)
        carouselModel.setProperty(i, "isCurrentWallpaper", true);
    }

    for (let i = 0; i < gridModel.count; i++) {
      if (gridModel.get(i).path === value)
        gridModel.setProperty(i, "isCurrentWallpaper", true);
    }
  }

  function refreshCurrentWallpaper() {
    const value = root.readCurrentWallpaper();
    if (value === "")
      return;

    root.currentWallpaper = value;
    root.markCurrentWallpaper(value);
  }

  readonly property color colAccent: palette.mPrimary || cfg.fallbackAccent
  readonly property color colSurface: palette.mSurface || cfg.fallbackSurface
  readonly property color colSurfaceVariant: palette.mSurfaceVariant || cfg.fallbackSurfaceVariant
  readonly property color colText: palette.mOnSurface || cfg.fallbackText
  readonly property color colOutline: palette.mOutline || cfg.fallbackOutline

  // ── Categories ────────────────────────────────────────────────────────────

  readonly property var categories: [
    { id: "all",    name: "All",    color: "#E5E7EB" },
    { id: "red",    name: "Red",    color: "#EF4444" },
    { id: "orange", name: "Orange", color: "#F97316" },
    { id: "yellow", name: "Yellow", color: "#EAB308" },
    { id: "green",  name: "Green",  color: "#22C55E" },
    { id: "cyan",   name: "Cyan",   color: "#06B6D4" },
    { id: "blue",   name: "Blue",   color: "#3B82F6" },
    { id: "purple", name: "Purple", color: "#8B5CF6" },
    { id: "pink",   name: "Pink",   color: "#EC4899" },
    { id: "gray",   name: "Gray",   color: "#6B7280" }
  ]

  readonly property var categoryRanks: ({
    red: 0,
    orange: 1,
    yellow: 2,
    green: 3,
    cyan: 4,
    blue: 5,
    purple: 6,
    pink: 7,
    gray: 8
  })

  // ── State ─────────────────────────────────────────────────────────────────

  property string wallpaperDir: ""
  property string currentWallpaper: ""

  property var rawItems: []

  readonly property string cacheDir: (Quickshell.env("XDG_CACHE_HOME") || ((Quickshell.env("HOME") || "") + "/.cache")) + "/wallpaper-picker/thumbs"

  property var thumbQueue: []
  property var thumbJobs: [null, null]

  property var quantizeQueue: []
  property var quantizeCurrent: null
  property bool quantizeBusy: false
  property int colorsDone: 0

  property bool loading: true
  property string loadError: ""
  property string colorFilter: "all"
  property string query: ""
  property bool gridMode: false

  property bool applying: false
  property bool closing: false
  property bool pickerVisible: false
  property string pendingApplyPath: ""
  property string applyError: ""

  property string themeMode: "dark"
  property bool themeBusy: false
  property string themePending: ""

  property string bgA: ""
  property string bgB: ""
  property bool showA: true

  property int lastFolderCount: -1

  readonly property int listHeight: Math.max(220, Math.min(cfg.sliceHeight, win.height - 250))
  readonly property int effectiveExpandedWidth: Math.max(320, Math.min(cfg.expandedWidth, win.width - 120))

  // ── Helpers ───────────────────────────────────────────────────────────────

  function categoryFor(h, s, v) {
    if (v < 0.12 || s < 0.14)
      return "gray";
    if (h < 15 || h >= 345)
      return "red";
    if (h < 45)
      return "orange";
    if (h < 75)
      return "yellow";
    if (h < 165)
      return "green";
    if (h < 200)
      return "cyan";
    if (h < 260)
      return "blue";
    if (h < 310)
      return "purple";
    return "pink";
  }

  function rankFor(category) {
    const rank = categoryRanks[category];
    return rank === undefined ? 8 : rank;
  }

  function itemByPath(path) {
    for (let i = 0; i < root.rawItems.length; i++) {
      if (root.rawItems[i].path === path)
        return root.rawItems[i];
    }
    return null;
  }

  function thumbPathFor(name, modified) {
    const stamp = modified && modified.getTime ? Math.floor(modified.getTime() / 1000) : 0;
    const safe = name.replace(/[^A-Za-z0-9._-]/g, "_");
    return root.cacheDir + "/" + safe + "-" + stamp + ".jpg";
  }

  function enqueueThumb(item) {
    if (!item || item.thumbReady || item.thumbQueued)
      return;

    item.thumbQueued = true;
    root.thumbQueue.push(item);
    root.pumpThumbs();
  }

  function pumpThumbs() {
    for (let slot = 0; slot < 2; slot++) {
      if (root.thumbJobs[slot] !== null || root.thumbQueue.length === 0)
        continue;

      const item = root.thumbQueue.shift();
      root.thumbJobs[slot] = item;

      const process = slot === 0 ? thumbProcessA : thumbProcessB;
      process.command = ["bash", Quickshell.shellPath("scripts/thumb.sh"), item.path, item.thumb];
      process.running = true;
    }
  }

  function markThumbReady(item) {
    for (let i = 0; i < carouselModel.count; i++) {
      if (carouselModel.get(i).path === item.path) {
        carouselModel.setProperty(i, "thumb", item.thumb);
        carouselModel.setProperty(i, "thumbReady", true);
      }
    }

    for (let i = 0; i < gridModel.count; i++) {
      if (gridModel.get(i).path === item.path) {
        gridModel.setProperty(i, "thumb", item.thumb);
        gridModel.setProperty(i, "thumbReady", true);
      }
    }
  }

  function thumbDone(slot, exitCode) {
    const item = root.thumbJobs[slot];
    root.thumbJobs[slot] = null;

    if (item) {
      if (exitCode !== 0)
        item.thumb = item.path;

      item.thumbReady = true;
      item.thumbQueued = false;

      root.markThumbReady(item);
      root.enqueueQuantize(item);

      const active = root.currentItem();
      if (active && active.path === item.path)
        root.updateBackground();
    }

    root.pumpThumbs();
  }

  function enqueueVisibleThumbs() {
    const count = carouselModel.count;
    if (count === 0)
      return;

    const current = Math.max(0, Math.min(carousel.currentIndex, count - 1));

    for (let distance = 0; distance < count; distance++) {
      if (distance === 0) {
        root.enqueueThumb(root.itemByPath(carouselModel.get(current).path));
      } else {
        if (current + distance < count)
          root.enqueueThumb(root.itemByPath(carouselModel.get(current + distance).path));
        if (current - distance >= 0)
          root.enqueueThumb(root.itemByPath(carouselModel.get(current - distance).path));
      }
    }
  }

  function prioritizeCurrentThumb() {
    const active = root.currentItem();
    if (!active)
      return;

    const item = root.itemByPath(active.path);
    if (item && !item.thumbReady && !item.thumbQueued) {
      item.thumbQueued = true;
      root.thumbQueue.unshift(item);
      root.pumpThumbs();
    }
  }

  function enqueueQuantize(item) {
    if (!item || item.classified || item.quantizeQueued)
      return;

    item.quantizeQueued = true;
    root.quantizeQueue.push(item);
    root.pumpQuantize();
  }

  function pumpQuantize() {
    if (root.quantizeBusy || root.quantizeQueue.length === 0)
      return;

    const item = root.quantizeQueue.shift();
    root.quantizeBusy = true;
    root.quantizeCurrent = item;
    quantizer.source = Qt.resolvedUrl(item.thumb);
    quantizeTimeout.restart();
  }

  function classifyItem(item, colors) {
    if (!item || item.classified)
      return;

    item.classified = true;

    let best = null;
    let bestScore = -1;

    for (let i = 0; i < colors.length; i++) {
      const color = colors[i];
      const score = color.hsvSaturation * (0.35 + 0.65 * color.hsvValue);

      if (score > bestScore) {
        bestScore = score;
        best = color;
      }
    }

    const hue = best ? best.hsvHue * 360 : 0;
    const sat = best ? best.hsvSaturation : 0;
    const val = best ? best.hsvValue : 0;

    item.hue = hue;
    item.sat = sat;
    item.val = val;
    item.category = root.categoryFor(hue, sat, val);
    item.rank = root.rankFor(item.category);
    root.colorsDone += 1;

    // Keep an active colour filter honest while new/changed files finish
    // classifying. Without a filter there is nothing to rebuild.
    if (root.colorFilter !== "all")
      filterRebuildTimer.restart();
  }

  function quantizerReady(colors) {
    if (!root.quantizeBusy)
      return;

    const item = root.quantizeCurrent;
    root.quantizeBusy = false;
    root.quantizeCurrent = null;
    quantizeTimeout.stop();
    root.classifyItem(item, colors);
    root.pumpQuantize();
  }

  function quantizerTimeout() {
    if (!root.quantizeBusy)
      return;

    const item = root.quantizeCurrent;
    root.quantizeBusy = false;
    root.quantizeCurrent = null;
    root.classifyItem(item, []);
    root.pumpQuantize();
  }

  function currentItem() {
    if (root.gridMode) {
      if (gridModel.count === 0)
        return null;

      let index = Math.max(0, Math.min(grid.currentIndex, gridModel.count - 1));
      return gridModel.get(index);
    }

    if (carouselModel.count === 0 || carousel.currentIndex < 0)
      return null;

    const item = carouselModel.get(carousel.currentIndex);
    return item && item.matches === true ? item : null;
  }

  function updateBackground() {
    backgroundTimer.restart();
  }

  function applyBackground() {
    if (!cfg.previewBackground)
      return;

    const item = currentItem();
    if (!item)
      return;

    const source = item.thumbReady && item.thumb ? item.thumb : item.path;
    if (!source)
      return;

    if (showA) {
      if (bgA === source)
        return;
      bgB = source;
      showA = false;
    } else {
      if (bgB === source)
        return;
      bgA = source;
      showA = true;
    }
  }

  function rebuildCarouselModel() {
    carouselModel.clear();

    for (let i = 0; i < rawItems.length; i++) {
      const item = rawItems[i];
      carouselModel.append({
        path: item.path,
        thumb: item.thumb,
        thumbReady: item.thumbReady,
        name: item.name,
        category: item.category,
        hue: item.hue,
        sat: item.sat,
        val: item.val,
        isCurrentWallpaper: item.path === currentWallpaper,
        matches: true,
        visibleRank: i
      });
    }
  }

  function refreshFilter(initial) {
    const previous = currentItem();
    const previousPath = previous ? previous.path : "";
    const needle = query.trim().toLowerCase();

    const filtered = [];
    const matchSet = {};

    for (let i = 0; i < rawItems.length; i++) {
      const item = rawItems[i];
      if (colorFilter !== "all" && item.category !== colorFilter)
        continue;
      if (needle !== "" && item.name.toLowerCase().indexOf(needle) === -1)
        continue;
      filtered.push(item);
      matchSet[item.path] = true;
    }

    let rank = 0;
    for (let i = 0; i < carouselModel.count; i++) {
      const row = carouselModel.get(i);
      const matches = matchSet[row.path] === true;
      const oldRank = row.visibleRank;

      carouselModel.setProperty(i, "matches", matches);

      if (matches)
        carouselModel.setProperty(i, "visibleRank", rank++);
      else if (oldRank === undefined || oldRank < 0)
        carouselModel.setProperty(i, "visibleRank", 0);
    }

    gridModel.clear();
    for (let i = 0; i < filtered.length; i++) {
      const item = filtered[i];
      gridModel.append({
        path: item.path,
        thumb: item.thumb,
        thumbReady: item.thumbReady,
        name: item.name,
        category: item.category,
        hue: item.hue,
        sat: item.sat,
        val: item.val,
        isCurrentWallpaper: item.path === currentWallpaper,
        matches: true,
        visibleRank: i
      });
    }

    if (filtered.length === 0) {
      carousel.currentIndex = -1;
      carousel.refreshMatching();
      grid.currentIndex = -1;
      updateBackground();
      return;
    }

    let targetPath = "";

    if (!initial && previousPath !== "" && matchSet[previousPath] === true)
      targetPath = previousPath;
    else if (currentWallpaper !== "" && matchSet[currentWallpaper] === true)
      targetPath = currentWallpaper;
    else
      targetPath = filtered[0].path;

    let carouselIndex = -1;
    for (let i = 0; i < carouselModel.count; i++) {
      if (carouselModel.get(i).path === targetPath) {
        carouselIndex = i;
        break;
      }
    }

    let gridIndex = -1;
    for (let i = 0; i < gridModel.count; i++) {
      if (gridModel.get(i).path === targetPath) {
        gridIndex = i;
        break;
      }
    }

    carousel.currentIndex = carouselIndex;
    carousel.refreshMatching();
    grid.currentIndex = gridIndex;
    updateBackground();
  }

  function syncFolderItems(initial) {
    if (folderModel.status !== FolderListModel.Ready)
      return;

    const count = folderModel.count;

    if (!initial && count === lastFolderCount && rawItems.length > 0)
      return;

    if (count === 0) {
      rawItems = [];
      carouselModel.clear();
      gridModel.clear();
      carousel.currentIndex = -1;
      carousel.refreshMatching();
      lastFolderCount = 0;
      loading = false;
      loadError = wallpaperDir !== "" ? "No wallpapers in " + wallpaperDir : "Wallpaper directory is empty";
      return;
    }

    const existing = {};
    for (let i = 0; i < rawItems.length; i++)
      existing[rawItems[i].path] = rawItems[i];

    const items = [];
    const fresh = [];
    const limit = Math.min(count, cfg.maxItems);

    for (let i = 0; i < limit; i++) {
      const name = folderModel.get(i, "fileName");
      const path = folderModel.get(i, "filePath");

      if (!path || !name)
        continue;

      const modified = folderModel.get(i, "fileModified");
      const thumb = root.thumbPathFor(name, modified);

      let item = existing[path];

      if (!item) {
        item = {
          path: path,
          name: name,
          thumb: thumb,
          thumbReady: false,
          thumbQueued: false,
          classified: false,
          quantizeQueued: false,
          category: "gray",
          hue: 0,
          sat: 0,
          val: 0,
          rank: 8
        };
        fresh.push(item);
      } else if (item.thumb !== thumb) {
        item.name = name;
        item.thumb = thumb;
        item.thumbReady = false;
        item.thumbQueued = false;
        item.classified = false;
        item.quantizeQueued = false;
        item.category = "gray";
        item.hue = 0;
        item.sat = 0;
        item.val = 0;
        item.rank = 8;
        fresh.push(item);
      } else {
        item.name = name;
      }

      items.push(item);
    }

    items.sort(function(a, b) { return a.name.localeCompare(b.name); });

    rawItems = items;
    lastFolderCount = count;
    loading = false;
    loadError = "";

    if (items.length === 0) {
      carouselModel.clear();
      gridModel.clear();
      carousel.currentIndex = -1;
      carousel.refreshMatching();
      loadError = "No decodable wallpapers in " + wallpaperDir;
      return;
    }

    thumbQueue = thumbQueue.filter(function(item) {
      return root.rawItems.indexOf(item) !== -1;
    });

    root.rebuildCarouselModel();
    root.refreshFilter(initial);

    if (fresh.length > 0) {
      const freshSet = {};
      for (let i = 0; i < fresh.length; i++)
        freshSet[fresh[i].path] = true;

      thumbQueue = thumbQueue.filter(function(item) {
        return !freshSet[item.path];
      });

      for (let i = fresh.length - 1; i >= 0; i--) {
        const item = fresh[i];
        if (!item.thumbReady) {
          item.thumbQueued = true;
          thumbQueue.unshift(item);
        }
      }

      root.pumpThumbs();
    }
  }

  function setColorFilter(id) {
    if (colorFilter === id)
      return;

    colorFilter = id;
    refreshFilter(false);
  }

  function cycleColorFilter(direction) {
    let index = 0;

    for (let i = 0; i < categories.length; i++) {
      if (categories[i].id === colorFilter) {
        index = i;
        break;
      }
    }

    index = ((index + direction) % categories.length + categories.length) % categories.length;
    setColorFilter(categories[index].id);
  }

  function toggleGrid() {
    const current = currentItem();
    if (!current)
      return;

    const path = current.path;
    gridMode = !gridMode;

    if (gridMode) {
      for (let i = 0; i < gridModel.count; i++) {
        if (gridModel.get(i).path === path) {
          grid.currentIndex = i;
          break;
        }
      }

      Qt.callLater(function() {
        grid.forceActiveFocus();
        grid.positionViewAtIndex(grid.currentIndex, GridView.Center);
      });
    } else {
      for (let i = 0; i < carouselModel.count; i++) {
        if (carouselModel.get(i).path === path) {
          carousel.currentIndex = i;
          break;
        }
      }

      carousel.refreshMatching();
      Qt.callLater(function() {
        carousel.forceActiveFocus();
      });
    }

    updateBackground();
  }

  function applyPath(path) {
    if (applying || closing || path === "")
      return;

    applying = true;
    applyError = "";
    root.pendingApplyPath = path;
    applyProcess.command = ["noctalia", "msg", "wallpaper-set", path];
    applyProcess.running = true;
  }

  function applyCurrent() {
    const item = currentItem();
    if (item)
      applyPath(item.path);
  }

  function applyRandom() {
    if (gridModel.count === 0 || applying)
      return;

    let index = Math.floor(Math.random() * gridModel.count);

    if (gridModel.count > 1 && index === grid.currentIndex)
      index = (index + 1) % gridModel.count;

    root.selectPath(gridModel.get(index).path);
    applyCurrent();
  }

  function toggleTheme() {
    if (themeBusy)
      return;

    const next = themeMode === "dark" ? "light" : "dark";
    themePending = next;
    themeBusy = true;

    themeSet.command = [
      "bash",
      Quickshell.shellPath("scripts/theme.sh"),
      next,
      cfg.wallpaperScheme
    ];

    themeSet.running = true;
  }

  function selectPath(path) {
    if (!path)
      return;

    let carouselIndex = -1;
    for (let i = 0; i < carouselModel.count; i++) {
      const row = carouselModel.get(i);
      if (row.path === path && row.matches === true) {
        carouselIndex = i;
        break;
      }
    }

    let gridIndex = -1;
    for (let i = 0; i < gridModel.count; i++) {
      if (gridModel.get(i).path === path) {
        gridIndex = i;
        break;
      }
    }

    if (carouselIndex >= 0) {
      carousel.currentIndex = carouselIndex;
      carousel.refreshMatching();
    }

    if (gridIndex >= 0)
      grid.currentIndex = gridIndex;

    updateBackground();
  }

  function primeBackground() {
    let item = currentItem();

    if (!item) {
      for (let i = 0; i < carouselModel.count; i++) {
        if (carouselModel.get(i).matches === true) {
          item = carouselModel.get(i);
          break;
        }
      }
    }

    if (item && item.thumbReady && item.thumb) {
      root.bgA = item.thumb;
      root.showA = true;
    }
  }

  function selectCurrentWallpaper() {
    if (currentWallpaper === "")
      return;

    root.selectPath(currentWallpaper);
  }

  function showPicker() {
    if (pickerVisible || applying)
      return;

    root.colorFilter = "all";
    root.query = "";
    searchTimer.stop();
    filterBar.clearSearch();
    root.refreshFilter(false);
    root.selectCurrentWallpaper();
    root.primeBackground();

    pickerVisible = true;
    win.visible = true;
    visual.opacity = 1;

    Qt.callLater(function() {
      if (root.gridMode)
        grid.forceActiveFocus();
      else
        carousel.forceActiveFocus();
    });
  }

  function hidePicker() {
    if (!pickerVisible)
      return;

    pickerVisible = false;
    win.visible = false;
    root.applyError = "";

    if (filterBar.searchInput.text !== "")
      filterBar.clearSearch();
  }

  function closePicker() {
    // Emergency close must never be blocked by a stuck wallpaper apply.
    if (applyProcess.running)
      applyProcess.running = false;

    applying = false;
    pendingApplyPath = "";
    root.hidePicker();
  }

  function finishPicker() {
    root.hidePicker();
  }

  function reload() {
    rawItems = [];
    carouselModel.clear();
    gridModel.clear();
    carousel.currentIndex = -1;
    carousel.refreshMatching();
    searchTimer.stop();

    thumbQueue = [];
    thumbJobs = [null, null];
    quantizeQueue = [];
    quantizeCurrent = null;
    quantizeBusy = false;
    colorsDone = 0;

    if (thumbProcessA.running)
      thumbProcessA.running = false;
    if (thumbProcessB.running)
      thumbProcessB.running = false;

    loading = true;
    loadError = "";
    lastFolderCount = -1;
    wallpaperDir = "";
    dirProcess.running = true;
    currentProcess.running = true;
  }

  // ── Processes and models ──────────────────────────────────────────────────

  Process {
    id: dirProcess
    command: [
      "sh",
      "-c",
      "command -v noctalia >/dev/null 2>&1 && noctalia msg config-get wallpaper.directory || true"
    ]

    stdout: StdioCollector {
      id: dirOutput
    }

    onExited: {
      let dir = dirOutput.text.trim().replace(/^['"]|['"]$/g, "");

      if (dir === "" && cfg.forcedWallpaperDir !== "")
        dir = cfg.forcedWallpaperDir;

      if (dir === "")
        dir = (Quickshell.env("HOME") || "") + "/Pictures/Wallpapers";

      root.wallpaperDir = dir;
    }
  }

  Process {
    id: currentProcess
    command: [
      "sh",
      "-c",
      "command -v noctalia >/dev/null 2>&1 && noctalia msg wallpaper-get || true"
    ]

    stdout: StdioCollector {
      id: currentOutput
    }

    onExited: {
      const value = currentOutput.text.trim();

      if (value !== "") {
        root.currentWallpaper = value;
        root.bgA = value;
        root.showA = true;
      }

      root.markCurrentWallpaper(value);
    }
  }

  Process {
    id: applyProcess
    command: []

    stderr: StdioCollector {
      id: applyOutput
    }

    onExited: function(exitCode) {
      root.applying = false;

      if (exitCode === 0) {
        if (root.pendingApplyPath !== "") {
          root.currentWallpaper = root.pendingApplyPath;
          root.markCurrentWallpaper(root.pendingApplyPath);
          root.bgA = root.pendingApplyPath;
          root.showA = true;
        }
        root.pendingApplyPath = "";
        root.finishPicker();
      } else {
        root.pendingApplyPath = "";
        const detail = applyOutput.text.trim();
        root.applyError = detail !== ""
          ? "Could not apply wallpaper: " + detail
          : "Could not apply wallpaper (noctalia exited with " + exitCode + ")";
      }
    }
  }

  Process {
    id: themeGet
    command: ["bash", Quickshell.shellPath("scripts/theme.sh"), "get"]

    stdout: StdioCollector {
      id: themeGetOutput
    }

    onExited: {
      const value = themeGetOutput.text.trim();
      root.themeMode = value === "light" ? "light" : "dark";
    }
  }

  Process {
    id: themeSet
    command: []

    stderr: StdioCollector {
      id: themeSetOutput
    }

    onExited: function(exitCode) {
      root.themeBusy = false;

      if (exitCode === 0) {
        root.themeMode = root.themePending;
      } else {
        const detail = themeSetOutput.text.trim();
        root.applyError = detail !== ""
          ? "Could not switch theme: " + detail
          : "Could not switch theme (noctalia exited with " + exitCode + ")";
      }
    }
  }

  Process {
    id: thumbProcessA
    command: []

    onExited: function(exitCode) {
      root.thumbDone(0, exitCode);
    }
  }

  Process {
    id: thumbProcessB
    command: []

    onExited: function(exitCode) {
      root.thumbDone(1, exitCode);
    }
  }

  FolderListModel {
    id: folderModel
    folder: root.wallpaperDir !== "" ? Qt.resolvedUrl(root.wallpaperDir) : ""
    nameFilters: ["*.png", "*.jpg", "*.jpeg", "*.webp", "*.avif", "*.bmp"]
    sortField: FolderListModel.Name
    showDirs: false
    showHidden: false

    onStatusChanged: {
      if (status === FolderListModel.Ready)
        root.syncFolderItems(root.rawItems.length === 0);
    }

    onCountChanged: {
      if (status === FolderListModel.Ready && count !== root.lastFolderCount)
        root.syncFolderItems(false);
    }
  }

  ListModel {
    id: carouselModel
  }

  ListModel {
    id: gridModel
  }

  // Colour analysis runs on the cached 900x900 thumb, one image at a time.
  // It never blocks the UI and never decodes an original wallpaper.
  ColorQuantizer {
    id: quantizer
    depth: 2
    rescaleSize: 32
    onColorsChanged: root.quantizerReady(colors)
  }

  Timer {
    id: quantizeTimeout
    interval: 400
    repeat: false
    onTriggered: root.quantizerTimeout()
  }

  Timer {
    id: searchTimer
    interval: 120
    repeat: false
    onTriggered: root.refreshFilter(false)
  }

  Timer {
    id: filterRebuildTimer
    interval: 60
    repeat: false
    onTriggered: root.refreshFilter(false)
  }

  Timer {
    id: backgroundTimer
    interval: 90
    repeat: false
    onTriggered: root.applyBackground()
  }

  // FolderListModel normally emits onCountChanged immediately. This is a
  // cheap safety net for filesystems where the watcher misses events.
  Timer {
    interval: 1500
    repeat: true
    running: true
    onTriggered: {
      if (folderModel.status === FolderListModel.Ready
          && folderModel.count !== root.lastFolderCount)
        root.syncFolderItems(false);
    }
  }

  // ── Window ────────────────────────────────────────────────────────────────

  PanelWindow {
    id: win

    screen: Quickshell.screens.length > 0 ? Quickshell.screens[0] : null

    anchors {
      top: true
      left: true
      right: true
      bottom: true
    }

    visible: false
    color: "transparent"
    exclusionMode: ExclusionMode.Ignore
    WlrLayershell.layer: WlrLayer.Overlay
    WlrLayershell.keyboardFocus: root.pickerVisible
      ? WlrKeyboardFocus.Exclusive
      : WlrKeyboardFocus.None
    WlrLayershell.namespace: "wallpaper-picker"

    Component.onCompleted: {
      root.currentWallpaper = root.readCurrentWallpaper();
      if (root.currentWallpaper !== "") {
        root.bgA = root.currentWallpaper;
        root.showA = true;
      }

      dirProcess.running = true;
      currentProcess.running = true;
      themeGet.running = true;
    }

    Item {
      id: visual
      anchors.fill: parent
      opacity: 1

      Rectangle {
        anchors.fill: parent
        color: root.colSurface
      }

      // Full-resolution wallpaper preview. Qt decodes it at screen width.
      Image {
        anchors.fill: parent
        source: root.bgA
        fillMode: Image.PreserveAspectCrop
        asynchronous: true
        cache: true
        smooth: true
        sourceSize.width: Math.min(win.width, 1600)
        opacity: root.showA ? 1 : 0

        Behavior on opacity {
          NumberAnimation {
            duration: 200
            easing.type: Easing.OutCubic
          }
        }
      }

      Image {
        anchors.fill: parent
        source: root.bgB
        fillMode: Image.PreserveAspectCrop
        asynchronous: true
        cache: true
        smooth: true
        sourceSize.width: Math.min(win.width, 1600)
        opacity: root.showA ? 0 : 1

        Behavior on opacity {
          NumberAnimation {
            duration: 200
            easing.type: Easing.OutCubic
          }
        }
      }

      Rectangle {
        anchors.fill: parent
        color: Qt.rgba(0, 0, 0, cfg.backdropDim)
      }

      Rectangle {
        anchors.fill: parent
        gradient: Gradient {
          GradientStop {
            position: 0.0
            color: Qt.rgba(0, 0, 0, 0.05)
          }
          GradientStop {
            position: 1.0
            color: Qt.rgba(0, 0, 0, cfg.backdropBottomShade)
          }
        }
      }

      MouseArea {
        anchors.fill: parent
        enabled: cfg.closeOnOutsideClick
        onClicked: root.closePicker()
      }

      Item {
        id: content
        anchors.fill: parent

        Keys.onPressed: function(event) {
          if (event.key === Qt.Key_Escape) {
            root.closePicker();
            event.accepted = true;
            return;
          }

          if (!filterBar.searchInput.activeFocus) {
            if (event.text === "/" || event.key === Qt.Key_Slash) {
              filterBar.focusSearch();
              event.accepted = true;
            } else if (event.key === Qt.Key_R) {
              root.applyRandom();
              event.accepted = true;
            } else if (event.key === Qt.Key_G) {
              root.toggleGrid();
              event.accepted = true;
            }
          }
        }

        Item {
          id: cardContainer
          width: parent.width
          height: filterBar.height + cfg.gapAfterPill + root.listHeight + cfg.bottomPadding
          anchors.centerIn: parent

          FilterBar {
            id: filterBar
            y: 0
            anchors.horizontalCenter: parent.horizontalCenter

            surface: root.colSurface
            textColor: root.colText
            outline: root.colOutline
            accent: root.colAccent

            categories: root.categories
            selectedId: root.colorFilter
            query: root.query
            gridMode: root.gridMode
            themeMode: root.themeMode
            themeBusy: root.themeBusy

            onCategorySelected: function(id) { root.setColorFilter(id); }
            onRandomClicked: root.applyRandom()
            onRefreshClicked: root.reload()
            onGridToggled: root.toggleGrid()
            onThemeToggled: root.toggleTheme()
            onQueryEdited: function(text) {
              root.query = text;
              searchTimer.restart();
            }
            onSearchAccepted: {
              searchTimer.stop();
              root.refreshFilter(false);
              root.applyCurrent();
            }
            onSearchCanceled: root.closePicker()
            onCloseRequested: root.closePicker()
            onFocusListRequested: {
              if (root.gridMode)
                grid.forceActiveFocus();
              else
                carousel.forceActiveFocus();
            }
          }

          Carousel {
            id: carousel
            y: filterBar.height + cfg.gapAfterPill
            anchors.horizontalCenter: parent.horizontalCenter

            width: win.width
            height: root.listHeight

            visible: !root.gridMode && !root.loading && carouselModel.count > 0
            enabled: visible

            model: carouselModel
            currentIndex: 0
            active: root.pickerVisible

            expandedWidth: root.effectiveExpandedWidth
            sliceWidth: cfg.sliceWidth
            sliceSpacing: cfg.sliceSpacing
            cardHeight: root.listHeight
            skewOffset: cfg.skewOffset
            cornerRadius: cfg.cornerRadius

            accent: root.colAccent
            surface: root.colSurface
            textColor: root.colText
            showFileNames: cfg.showFileNames

            onSelectionChanged: {
              root.prioritizeCurrentThumb();
              root.updateBackground();
            }
            onActivated: function(path) { root.applyPath(path); }
            onApplyRequested: root.applyCurrent()
            onCloseRequested: root.closePicker()
            onFilterStep: function(direction) { root.cycleColorFilter(direction); }
          }

          GridView {
            id: grid
            y: filterBar.height + cfg.gapAfterPill
            anchors.horizontalCenter: parent.horizontalCenter

            width: Math.min(win.width - 120, 1500)
            height: Math.max(200, win.height - cardContainer.y - y - 50)
            cellWidth: Math.floor((width - 48) / 5)
            cellHeight: Math.floor(cellWidth * 9 / 16) + 34
            clip: true

            visible: root.gridMode && !root.loading && gridModel.count > 0
            enabled: visible
            focus: root.gridMode

            model: gridModel
            currentIndex: 0
            keyNavigationWraps: false
            boundsBehavior: Flickable.StopAtBounds

            onCurrentIndexChanged: {
              if (!root.gridMode || grid.currentIndex < 0 || grid.currentIndex >= gridModel.count)
                return;

              const path = gridModel.get(grid.currentIndex).path;
              root.selectPath(path);
              root.updateBackground();
            }

            Keys.onReturnPressed: function(event) {
              root.applyCurrent();
              event.accepted = true;
            }

            Keys.onEnterPressed: function(event) {
              root.applyCurrent();
              event.accepted = true;
            }

            Keys.onEscapePressed: function(event) {
              root.closePicker();
              event.accepted = true;
            }

            delegate: Item {
              id: gridTile

              required property int index
              required property var model

              width: grid.cellWidth - 12
              height: grid.cellHeight - 12

              readonly property bool current: grid.currentIndex === index
              readonly property bool hovered: tileMouse.containsMouse

              Rectangle {
                anchors.fill: parent
                radius: 12
                color: "#1A1C24"
                clip: true

                Image {
                  anchors.fill: parent
                  source: model.thumbReady && model.thumb !== "" ? model.thumb : model.path
                  fillMode: Image.PreserveAspectCrop
                  asynchronous: true
                  cache: false
                  smooth: true
                  sourceSize.width: 640
                  sourceSize.height: 360
                }

                Rectangle {
                  anchors.fill: parent
                  color: gridTile.current
                    ? "transparent"
                    : (gridTile.hovered ? "#00000011" : "#00000033")
                }

                Rectangle {
                  anchors.fill: parent
                  radius: 12
                  color: "transparent"
                  border.width: gridTile.current ? 2.5 : 1
                  border.color: gridTile.current
                    ? root.colAccent
                    : (gridTile.hovered
                      ? Qt.rgba(root.colAccent.r, root.colAccent.g, root.colAccent.b, 0.55)
                      : "#33FFFFFF")
                }

                Rectangle {
                  anchors {
                    left: parent.left
                    right: parent.right
                    bottom: parent.bottom
                  }
                  height: 46
                  gradient: Gradient {
                    GradientStop {
                      position: 0.0
                      color: "transparent"
                    }
                    GradientStop {
                      position: 1.0
                      color: "#CC000000"
                    }
                  }
                }

                Text {
                  anchors {
                    left: parent.left
                    right: parent.right
                    bottom: parent.bottom
                    leftMargin: 10
                    rightMargin: 10
                    bottomMargin: 9
                  }
                  text: model.name
                  color: "#E8FFFFFF"
                  font.family: "DejaVu Sans"
                  font.pixelSize: 12
                  elide: Text.ElideMiddle
                  maximumLineCount: 1
                }
              }

              MouseArea {
                id: tileMouse
                anchors.fill: parent
                hoverEnabled: true
                cursorShape: Qt.PointingHandCursor

                onClicked: {
                  grid.currentIndex = index;
                  carousel.currentIndex = index;
                  root.applyPath(model.path);
                }
              }
            }
          }
        }

        // ── Loading ──────────────────────────────────────────────────────────

        Item {
          visible: root.loading
          anchors {
            top: cardContainer.top
            topMargin: filterBar.height + cfg.gapAfterPill + 80
            horizontalCenter: parent.horizontalCenter
          }
          width: 320
          height: 120

          Item {
            id: spinner
            width: 38
            height: 38
            anchors.horizontalCenter: parent.horizontalCenter

            Rectangle {
              anchors.fill: parent
              radius: width / 2
              color: "transparent"
              border.width: 3
              border.color: "#26FFFFFF"
            }

            Rectangle {
              width: 7
              height: 7
              radius: 3.5
              color: root.colAccent
              anchors {
                horizontalCenter: parent.horizontalCenter
                top: parent.top
                topMargin: -1
              }
            }

            RotationAnimator on rotation {
              from: 0
              to: 360
              duration: 900
              loops: Animation.Infinite
              running: root.loading
            }
          }

          Text {
            anchors {
              top: spinner.bottom
              topMargin: 18
              horizontalCenter: parent.horizontalCenter
            }
            text: "Scanning wallpapers…"
            color: Qt.rgba(root.colText.r, root.colText.g, root.colText.b, 0.75)
            font.family: "DejaVu Sans"
            font.pixelSize: 14
          }
        }

        // ── Empty / error ────────────────────────────────────────────────────

        Column {
          visible: !root.loading && root.scanError === ""
            && (root.gridMode ? gridModel.count : carousel.matchingCount) === 0
          anchors {
            top: cardContainer.top
            topMargin: filterBar.height + cfg.gapAfterPill + 70
            horizontalCenter: parent.horizontalCenter
          }
          width: Math.min(680, win.width - 100)
          spacing: 12

          Text {
            anchors.horizontalCenter: parent.horizontalCenter
            text: root.loadError !== ""
              ? "Could not load wallpapers"
              : (root.colorFilter !== "all" || root.query !== ""
                ? "Nothing matches this filter"
                : "No wallpapers found")
            color: root.loadError !== "" ? "#FF8A80" : root.colText
            font.family: "DejaVu Sans"
            font.pixelSize: 17
            font.weight: Font.DemiBold
          }

          Text {
            anchors.horizontalCenter: parent.horizontalCenter
            width: parent.width
            text: root.loadError !== "" ? root.loadError : root.wallpaperDir
            color: Qt.rgba(root.colText.r, root.colText.g, root.colText.b, 0.6)
            font.family: "DejaVu Sans"
            font.pixelSize: 12
            horizontalAlignment: Text.AlignHCenter
            wrapMode: Text.Wrap
          }

          Rectangle {
            anchors.horizontalCenter: parent.horizontalCenter
            width: retryLabel.implicitWidth + 30
            height: 34
            radius: 17
            color: retryMouse.containsMouse
              ? Qt.rgba(root.colAccent.r, root.colAccent.g, root.colAccent.b, 0.25)
              : "#1AFFFFFF"
            border.width: 1
            border.color: Qt.rgba(root.colAccent.r, root.colAccent.g, root.colAccent.b, 0.6)

            Text {
              id: retryLabel
              anchors.centerIn: parent
              text: "Retry"
              color: root.colAccent
              font.family: "DejaVu Sans"
              font.pixelSize: 12
              font.weight: Font.Medium
            }

            MouseArea {
              id: retryMouse
              anchors.fill: parent
              hoverEnabled: true
              cursorShape: Qt.PointingHandCursor
              onClicked: root.reload()
            }
          }
        }

        // ── Apply error ──────────────────────────────────────────────────────

        Rectangle {
          visible: root.applyError !== ""
          anchors {
            bottom: parent.bottom
            bottomMargin: 40
            horizontalCenter: parent.horizontalCenter
          }
          width: Math.min(700, win.width - 120)
          height: applyErrorLabel.implicitHeight + 26
          radius: 12
          color: "#DD2A0F14"
          border.width: 1
          border.color: "#66FF8A80"

          Text {
            id: applyErrorLabel
            anchors {
              fill: parent
              margins: 13
            }
            text: root.applyError
            color: "#FFB4AB"
            font.family: "DejaVu Sans"
            font.pixelSize: 12
            wrapMode: Text.Wrap
            verticalAlignment: Text.AlignVCenter
          }
        }
      }
    }
  }
}
