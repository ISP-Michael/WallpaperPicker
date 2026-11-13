import QtQuick
import QtQuick.Shapes
import QtQuick.Effects

// A single wallpaper card. The row is a circular coverflow: narrow cards are
// parallelograms, the current card expands into a wide preview.
//
// Geometry is the same rounded trapezoid used by skwd-wall's SliceDelegate
// (MIT, liixini), rewritten without the flip/tag machinery.

Item {
  id: card

  property string path: ""
  property string thumb: ""
  property bool thumbReady: false
  property string name: ""
  property bool isCurrent: false
  property bool isCurrentWallpaper: false
  property bool nearViewport: true
  property bool hovered: hoverArea.containsMouse

  property int expandedWidth: 900
  property int sliceWidth: 135
  property int cardHeight: 420
  property int skewOffset: 30
  property real cornerRadius: 16

  property color accent: "#33b1ff"
  property color surface: "#161616"
  property color textColor: "#f2f4f8"
  property bool showFileName: true
  property real wheelAccum: 0
  property double lastWheelAt: 0

  signal selected()
  signal activated()
  signal wheelUp()
  signal wheelDown()

  width: isCurrent ? expandedWidth : sliceWidth
  height: cardHeight
  z: isCurrent ? 100 : (hovered ? 90 : 50)
  visible: opacity > 0.001

  // ── Shape geometry ────────────────────────────────────────────────────────

  readonly property real sk: Math.abs(skewOffset)
  readonly property real topLeft: skewOffset >= 0 ? sk : 0
  readonly property real topRight: skewOffset >= 0 ? width : width - sk
  readonly property real botRight: skewOffset >= 0 ? width - sk : width
  readonly property real botLeft: skewOffset >= 0 ? 0 : sk

  readonly property real slantSx: botLeft - topLeft
  readonly property real slantLen: Math.max(0.001, Math.sqrt(slantSx * slantSx + height * height))
  readonly property real flatW: Math.max(0.001, topRight - topLeft)
  readonly property real rcMax: Math.max(0, Math.min(flatW / 2 - 1, slantLen / 2 - 1))
  readonly property real r: Math.max(0, Math.min(cornerRadius, rcMax))
  readonly property real slf: slantSx / slantLen
  readonly property real hf: height / slantLen

  readonly property real tlInX: topLeft + r * slf
  readonly property real tlInY: r * hf
  readonly property real tlOutX: topLeft + r
  readonly property real trInX: topRight - r
  readonly property real trOutX: topRight + r * slf
  readonly property real trOutY: r * hf
  readonly property real brInX: botRight - r * slf
  readonly property real brInY: height - r * hf
  readonly property real brOutX: botRight - r
  readonly property real blInX: botLeft + r
  readonly property real blOutX: botLeft - r * slf
  readonly property real blOutY: height - r * hf

  containmentMask: Item {
    function contains(point) {
      if (card.width <= 0 || card.height <= 0)
        return false;

      const t = point.y / card.height;
      const left = card.topLeft * (1 - t) + card.botLeft * t;
      const right = card.topRight * (1 - t) + card.botRight * t;

      return point.x >= left && point.x <= right && point.y >= 0 && point.y <= card.height;
    }
  }

  // ── Mask ──────────────────────────────────────────────────────────────────

  Item {
    id: maskItem
    anchors.fill: parent
    visible: false
    layer.enabled: card.nearViewport
    layer.smooth: true

    Shape {
      width: card.width
      height: card.height
      antialiasing: true
      preferredRendererType: Shape.CurveRenderer

      ShapePath {
        fillColor: "white"
        strokeColor: "transparent"
        startX: card.tlOutX
        startY: 0
        PathLine { x: card.trInX; y: 0 }
        PathQuad { x: card.trOutX; y: card.trOutY; controlX: card.topRight; controlY: 0 }
        PathLine { x: card.brInX; y: card.brInY }
        PathQuad { x: card.brOutX; y: card.height; controlX: card.botRight; controlY: card.height }
        PathLine { x: card.blInX; y: card.height }
        PathQuad { x: card.blOutX; y: card.blOutY; controlX: card.botLeft; controlY: card.height }
        PathLine { x: card.tlInX; y: card.tlInY }
        PathQuad { x: card.tlOutX; y: 0; controlX: card.topLeft; controlY: 0 }
      }
    }
  }

  // ── Image ─────────────────────────────────────────────────────────────────

  Item {
    anchors.fill: parent
    layer.enabled: card.nearViewport
    layer.smooth: true
    layer.effect: MultiEffect {
      maskEnabled: true
      maskSource: maskItem
      maskThresholdMin: 0.3
      maskSpreadAtMin: 0.3
    }

    Rectangle {
      anchors.fill: parent
      color: "#191b23"
    }

    Image {
      anchors.fill: parent
      source: card.nearViewport
        ? (card.thumbReady && card.thumb !== "" ? card.thumb : card.path)
        : ""
      fillMode: Image.PreserveAspectCrop
      asynchronous: true
      cache: false
      smooth: true
      sourceSize.width: card.isCurrent
        ? (card.window ? card.window.width : card.expandedWidth)
        : card.sliceWidth
      sourceSize.height: card.isCurrent ? 0 : card.cardHeight
    }

    Rectangle {
      anchors.fill: parent
      color: card.isCurrent ? "transparent" : (card.hovered ? "#00000018" : "#00000055")

      Behavior on color {
        ColorAnimation { duration: 180 }
      }
    }
  }

  // ── Border ────────────────────────────────────────────────────────────────

  Shape {
    width: card.width
    height: card.height
    antialiasing: true
    preferredRendererType: Shape.CurveRenderer

    ShapePath {
      fillColor: "transparent"
      strokeColor: card.isCurrent
        ? card.accent
        : (card.hovered
          ? Qt.rgba(card.accent.r, card.accent.g, card.accent.b, 0.65)
          : "#66000000")
      strokeWidth: card.isCurrent ? 2.0 : 1.2

      Behavior on strokeColor {
        ColorAnimation { duration: 180 }
      }

      startX: card.tlOutX
      startY: 0
      PathLine { x: card.trInX; y: 0 }
      PathQuad { x: card.trOutX; y: card.trOutY; controlX: card.topRight; controlY: 0 }
      PathLine { x: card.brInX; y: card.brInY }
      PathQuad { x: card.brOutX; y: card.height; controlX: card.botRight; controlY: card.height }
      PathLine { x: card.blInX; y: card.height }
      PathQuad { x: card.blOutX; y: card.blOutY; controlX: card.botLeft; controlY: card.height }
      PathLine { x: card.tlInX; y: card.tlInY }
      PathQuad { x: card.tlOutX; y: 0; controlX: card.topLeft; controlY: 0 }
    }
  }

  // ── Applied-wallpaper marker ──────────────────────────────────────────────

  Rectangle {
    visible: card.isCurrentWallpaper && card.width > 180
    width: 26
    height: 26
    radius: 13
    color: "#99000000"
    anchors {
      top: parent.top
      right: parent.right
      margins: 16
    }

    Text {
      anchors.centerIn: parent
      text: "★"
      color: card.accent
      font.pixelSize: 14
      font.family: "DejaVu Sans"
    }
  }

  // ── File name ─────────────────────────────────────────────────────────────

  Rectangle {
    visible: card.isCurrent && card.showFileName
    anchors {
      bottom: parent.bottom
      horizontalCenter: parent.horizontalCenter
      bottomMargin: 18
    }
    width: Math.min(fileName.implicitWidth + 28, Math.max(80, card.width - 100))
    height: 28
    radius: 14
    color: "#B3000000"

    Text {
      id: fileName
      anchors.centerIn: parent
      width: parent.width - 22
      text: card.name
      color: "#E8FFFFFF"
      font.family: "DejaVu Sans"
      font.pixelSize: 13
      renderType: Text.NativeRendering
      horizontalAlignment: Text.AlignHCenter
      elide: Text.ElideMiddle
      maximumLineCount: 1
    }
  }

  // ── Input ─────────────────────────────────────────────────────────────────

  MouseArea {
    id: hoverArea
    anchors.fill: parent
    hoverEnabled: true
    cursorShape: Qt.PointingHandCursor

    onClicked: {
      if (card.isCurrent)
        card.activated();
      else
        card.selected();
    }

    onWheel: function(wheel) {
      const horizontal = wheel.angleDelta.y === 0;
      const delta = horizontal ? -wheel.angleDelta.x : wheel.angleDelta.y;
      card.wheelAccum += delta;

      const now = Date.now();
      if (Math.abs(card.wheelAccum) >= 120 && now - card.lastWheelAt >= 160) {
        if (card.wheelAccum > 0)
          card.wheelUp();
        else
          card.wheelDown();
        card.wheelAccum = 0;
        card.lastWheelAt = now;
      }

      wheel.accepted = true;
    }
  }
}
