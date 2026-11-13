import QtQuick

// Circular coverflow with stable cards. Search/colour filtering changes the
// `matches` role instead of rebuilding the model, so the current card never
// flickers or re-enters.
Item {
  id: carousel

  property var model: null
  property int currentIndex: 0
  property bool active: true

  property int expandedWidth: 900
  property int sliceWidth: 135
  property int sliceSpacing: 6
  property int cardHeight: 420
  property int skewOffset: 30
  property real cornerRadius: 16

  property color accent: "#33b1ff"
  property color surface: "#161616"
  property color textColor: "#f2f4f8"
  property bool showFileNames: true

  readonly property int count: model ? model.count : 0
  property int matchingCount: 0
  property int currentRank: -1
  property real currentCardWidth: expandedWidth
  property real wheelAccum: 0
  property double lastWheelAt: 0

  signal activated(string path)
  signal selectionChanged()
  signal applyRequested()
  signal closeRequested()
  signal filterStep(int direction)

  focus: true
  clip: true

  onCountChanged: {
    if (count === 0) {
      currentIndex = -1;
      matchingCount = 0;
      currentRank = -1;
      return;
    }

    if (currentIndex < 0 || currentIndex >= count)
      currentIndex = 0;

    refreshMatching();
  }

  onCurrentIndexChanged: {
    refreshMatching();
    if (matchingCount > 0)
      selectionChanged();
  }

  function refreshMatching() {
    if (!model || count === 0) {
      matchingCount = 0;
      currentRank = -1;
      return;
    }

    let rank = 0;
    let current = -1;

    for (let i = 0; i < count; i++) {
      const item = model.get(i);
      if (item.matches !== true)
        continue;

      if (i === currentIndex)
        current = rank;

      rank++;
    }

    matchingCount = rank;
    currentRank = current;
  }

  function setIndex(index) {
    if (!model || index < 0 || index >= count)
      return;

    const item = model.get(index);
    if (item && item.matches === true)
      currentIndex = index;
  }

  function step(delta) {
    if (!model || count === 0 || matchingCount === 0)
      return;

    let index = currentIndex;

    for (let i = 0; i < count; i++) {
      index = (index + delta + count) % count;
      const item = model.get(index);
      if (item && item.matches === true) {
        currentIndex = index;
        return;
      }
    }
  }

  function currentPath() {
    if (!model || count === 0 || currentIndex < 0)
      return "";

    const item = model.get(currentIndex);
    return item && item.matches === true ? item.path : "";
  }

  Keys.onPressed: function(event) {
    const text = String(event.text || "").toLowerCase();

    // Layout-independent physical keys plus the Russian letters on the same
    // physical keys (ЙЦУКЕН: h=р, l=д, j=о, k=л).
    if (event.key === Qt.Key_H || text === "h" || text === "р") {
      carousel.step(-1);
      event.accepted = true;
    } else if (event.key === Qt.Key_L || text === "l" || text === "д") {
      carousel.step(1);
      event.accepted = true;
    } else if (event.key === Qt.Key_J || text === "j" || text === "о") {
      carousel.step(1);
      event.accepted = true;
    } else if (event.key === Qt.Key_K || text === "k" || text === "л") {
      carousel.step(-1);
      event.accepted = true;
    }
  }

  Keys.onLeftPressed: function(event) {
    if (event.modifiers & Qt.ShiftModifier)
      carousel.filterStep(-1);
    else
      carousel.step(-1);
    event.accepted = true;
  }

  Keys.onRightPressed: function(event) {
    if (event.modifiers & Qt.ShiftModifier)
      carousel.filterStep(1);
    else
      carousel.step(1);
    event.accepted = true;
  }

  Keys.onReturnPressed: function(event) {
    carousel.applyRequested();
    event.accepted = true;
  }

  Keys.onEnterPressed: function(event) {
    carousel.applyRequested();
    event.accepted = true;
  }

  Keys.onEscapePressed: function(event) {
    carousel.closeRequested();
    event.accepted = true;
  }

  MouseArea {
    anchors.fill: parent
    acceptedButtons: Qt.NoButton

    onWheel: function(wheel) {
      const horizontal = wheel.angleDelta.y === 0;
      const delta = horizontal ? -wheel.angleDelta.x : wheel.angleDelta.y;
      carousel.wheelAccum += delta;

      // Touchpads send many tiny deltas. Require a larger gesture and allow
      // at most one card change per 160 ms, otherwise it jumps several cards.
      const now = Date.now();
      if (Math.abs(carousel.wheelAccum) >= 120 && now - carousel.lastWheelAt >= 160) {
        if (carousel.wheelAccum > 0)
          carousel.step(-1);
        else
          carousel.step(1);
        carousel.wheelAccum = 0;
        carousel.lastWheelAt = now;
      }

      wheel.accepted = true;
    }
  }

  Repeater {
    model: carousel.model

    delegate: WallpaperCard {
      required property int index
      required property var model

      readonly property bool matches: model.matches === true
      readonly property int visibleRank: model.visibleRank !== undefined ? model.visibleRank : -1

      readonly property int delta: {
        if (!matches || visibleRank < 0 || carousel.currentRank < 0)
          return 0;

        let d = visibleRank - carousel.currentRank;
        const n = carousel.matchingCount;

        if (n > 1) {
          if (d > n / 2)
            d -= n;
          if (d < -n / 2)
            d += n;
        }

        return d;
      }

      x: {
        const step = carousel.sliceWidth + carousel.sliceSpacing;
        const left = carousel.width / 2 - carousel.currentCardWidth / 2;

        if (delta === 0)
          return left;
        if (delta < 0)
          return left + delta * step;
        return left + carousel.currentCardWidth + carousel.sliceSpacing + (delta - 1) * step;
      }

      opacity: matches ? 1 : 0
      z: isCurrent ? 100 : (hovered ? 90 : 50 - Math.min(Math.abs(delta), 50))
      nearViewport: carousel.active
        && (matches || opacity > 0.01)
        && Math.abs(delta) <= 4

      Behavior on x {
        enabled: !isCurrent
        NumberAnimation {
          duration: 110
          easing.type: Easing.OutCubic
        }
      }

      path: model.path
      thumb: model.thumb
      thumbReady: model.thumbReady === true
      name: model.name
      isCurrent: index === carousel.currentIndex && matches
      isCurrentWallpaper: model.isCurrentWallpaper === true

      expandedWidth: carousel.expandedWidth
      sliceWidth: carousel.sliceWidth
      cardHeight: carousel.cardHeight
      skewOffset: carousel.skewOffset
      cornerRadius: carousel.cornerRadius
      accent: carousel.accent
      surface: carousel.surface
      textColor: carousel.textColor
      showFileName: carousel.showFileNames

      onWidthChanged: {
        if (isCurrent)
          carousel.currentCardWidth = width;
      }

      Component.onCompleted: {
        if (isCurrent)
          carousel.currentCardWidth = width;
      }

      onSelected: carousel.setIndex(index)
      onActivated: carousel.activated(path)
      onWheelUp: carousel.step(-1)
      onWheelDown: carousel.step(1)
    }
  }
}
