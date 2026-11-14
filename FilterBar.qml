import QtQuick
import QtQuick.Effects
import Quickshell

// Floating toolbar: active colour, view toggles, colour strip and search.
Item {
  id: root

  property color surface: "#161616"
  property color textColor: "#f2f4f8"
  property color outline: "#525252"
  property color accent: "#33b1ff"

  property var categories: []
  property string selectedId: "all"
  property string hoveredName: ""
  property color hoveredColor: "transparent"
  property string query: ""
  property bool gridMode: false
  property string themeMode: "dark"
  property bool themeBusy: false

  signal categorySelected(string id)
  signal randomClicked()
  signal refreshClicked()
  signal gridToggled()
  signal themeToggled()
  signal queryEdited(string text)
  signal searchAccepted()
  signal searchCanceled()
  signal focusListRequested()
  signal closeRequested()

  property alias searchInput: search

  readonly property var activeCategory: {
    for (let i = 0; i < categories.length; i++) {
      if (categories[i].id === selectedId)
        return categories[i];
    }
    return categories.length > 0
      ? categories[0]
      : { id: "all", name: "All", color: "#E5E7EB" };
  }

  readonly property color labelColor: hoveredName !== "" ? hoveredColor : activeCategory.color
  readonly property string labelText: hoveredName !== "" ? hoveredName : activeCategory.name

  width: row.implicitWidth + 24
  height: 46

  function focusSearch() {
    search.forceActiveFocus();
  }

  function clearSearch() {
    search.text = "";
    root.queryEdited("");
  }

  component PillIcon: Image {
    id: icon

    property string iconName: ""
    property color iconColor: root.textColor
    property int iconSize: 18

    width: iconSize
    height: iconSize
    source: iconName !== "" ? Quickshell.iconPath(iconName, true) : ""
    sourceSize.width: iconSize
    sourceSize.height: iconSize
    fillMode: Image.PreserveAspectFit
    smooth: true

    layer.enabled: source !== ""
    layer.effect: MultiEffect {
      colorization: 1.0
      colorizationColor: icon.iconColor
    }
  }

  component GridModeIcon: Item {
    id: gridIcon

    property bool grid: false
    property color iconColor: root.textColor

    width: 22
    height: 22

    Repeater {
      model: gridIcon.grid ? 4 : 3

      delegate: Rectangle {
        required property int index

        width: gridIcon.grid ? 9 : 20
        height: gridIcon.grid ? 9 : 3
        radius: gridIcon.grid ? 2 : 1.5
        color: gridIcon.iconColor
        x: gridIcon.grid ? (index % 2) * 12 + 1 : 1
        y: gridIcon.grid ? Math.floor(index / 2) * 12 + 1 : 2 + index * 6
      }
    }
  }

  component PillButton: Rectangle {
    id: button

    property string glyph: ""
    property string icon: ""
    property int iconSize: 18
    property bool active: false
    signal clicked()

    readonly property string iconSource: icon !== "" ? Quickshell.iconPath(icon, true) : ""

    width: 30
    height: 30
    radius: 15
    color: buttonMouse.containsMouse ? "#1AFFFFFF" : "transparent"

    PillIcon {
      anchors.centerIn: parent
      iconName: button.icon
      iconSize: button.iconSize
      visible: button.iconSource !== ""
      iconColor: button.active
        ? root.accent
        : Qt.rgba(root.textColor.r, root.textColor.g, root.textColor.b, 0.85)
    }

    Text {
      anchors.centerIn: parent
      text: button.glyph
      visible: button.iconSource === ""
      color: button.active
        ? root.accent
        : Qt.rgba(root.textColor.r, root.textColor.g, root.textColor.b, 0.85)
      font.family: "DejaVu Sans"
      font.pixelSize: 18
      renderType: Text.NativeRendering
    }

    MouseArea {
      id: buttonMouse
      anchors.fill: parent
      hoverEnabled: true
      cursorShape: Qt.PointingHandCursor
      onClicked: button.clicked()
    }
  }

  Rectangle {
    anchors.fill: parent
    radius: height / 2
    color: Qt.rgba(root.surface.r, root.surface.g, root.surface.b, 0.88)
  }

  MouseArea {
    anchors.fill: parent
    onClicked: {}
  }

  Row {
    id: row
    anchors.centerIn: parent
    spacing: 8

    // Active colour name ───────────────────────────────────────────────────

    Rectangle {
      width: 86
      height: 28
      radius: 14
      color: "#14FFFFFF"

      Row {
        id: labelRow
        anchors.centerIn: parent
        spacing: 6

        Rectangle {
          width: 10
          height: 10
          radius: 5
          color: root.labelColor
          anchors.verticalCenter: parent.verticalCenter
        }

        Text {
          text: root.labelText
          color: root.textColor
          font.family: "DejaVu Sans"
          font.pixelSize: 13
          font.weight: Font.Medium
          renderType: Text.NativeRendering
          anchors.verticalCenter: parent.verticalCenter
        }
      }

      MouseArea {
        anchors.fill: parent
        cursorShape: Qt.PointingHandCursor
        onClicked: root.categorySelected("all")
      }
    }

    Rectangle {
      width: 1
      height: 20
      color: "#1AFFFFFF"
      anchors.verticalCenter: parent.verticalCenter
    }

    // View / refresh / random ───────────────────────────────────────────────

    Rectangle {
      id: gridModeButton

      width: 34
      height: 34
      radius: 17
      color: gridModeMouse.containsMouse ? "#1AFFFFFF" : "transparent"

      GridModeIcon {
        anchors.centerIn: parent
        grid: root.gridMode
        iconColor: root.gridMode
          ? root.accent
          : Qt.rgba(root.textColor.r, root.textColor.g, root.textColor.b, 0.85)
      }

      MouseArea {
        id: gridModeMouse
        anchors.fill: parent
        hoverEnabled: true
        cursorShape: Qt.PointingHandCursor
        onClicked: root.gridToggled()
      }
    }

    PillButton {
      icon: "view-refresh"
      glyph: "⟳"
      onClicked: root.refreshClicked()
    }

    PillButton {
      icon: "media-playlist-shuffle"
      glyph: "⇄"
      onClicked: root.randomClicked()
    }

    Rectangle {
      width: 90
      height: 28
      radius: 14
      color: "#14FFFFFF"
      opacity: root.themeBusy ? 0.55 : 1.0

      Row {
        id: themeRow
        anchors.centerIn: parent
        spacing: 5

        Rectangle {
          width: 8
          height: 8
          radius: 4
          color: root.themeMode === "dark" ? root.accent : "#FFB74D"
          anchors.verticalCenter: parent.verticalCenter
        }

        Text {
          text: root.themeMode === "dark" ? "Dark" : "Light"
          color: root.textColor
          font.family: "DejaVu Sans"
          font.pixelSize: 12
          font.weight: Font.Medium
          renderType: Text.NativeRendering
          anchors.verticalCenter: parent.verticalCenter
        }
      }

      MouseArea {
        anchors.fill: parent
        cursorShape: Qt.PointingHandCursor
        onClicked: root.themeToggled()
      }
    }

    Rectangle {
      width: 1
      height: 20
      color: "#1AFFFFFF"
      anchors.verticalCenter: parent.verticalCenter
    }

    // Colour strip ──────────────────────────────────────────────────────────

    Row {
      spacing: 5
      anchors.verticalCenter: parent.verticalCenter

      Repeater {
        model: root.categories

        Item {
          width: 18
          height: 18

          readonly property bool selected: root.selectedId === modelData.id
          readonly property bool hovered: dotMouse.containsMouse

          Rectangle {
            anchors.centerIn: parent
            width: 15
            height: 15
            radius: 7.5
            color: modelData.color
            scale: parent.selected ? 1.18 : (parent.hovered ? 1.12 : 1.0)

            Behavior on scale {
              NumberAnimation {
                duration: 130
                easing.type: Easing.OutBack
              }
            }
          }

          MouseArea {
            id: dotMouse
            anchors.fill: parent
            hoverEnabled: true
            cursorShape: Qt.PointingHandCursor

            onEntered: {
              root.hoveredName = modelData.name;
              root.hoveredColor = modelData.color;
            }
            onExited: {
              root.hoveredName = "";
            }
            onClicked: root.categorySelected(modelData.id)
          }
        }
      }
    }

    Rectangle {
      width: 1
      height: 20
      color: "#1AFFFFFF"
      anchors.verticalCenter: parent.verticalCenter
    }

    // Search ────────────────────────────────────────────────────────────────

    Rectangle {
      id: searchBox
      width: 200
      height: 28
      radius: 14
      color: "#14FFFFFF"

      Row {
        id: searchRow
        anchors.fill: parent
        anchors.leftMargin: 10
        anchors.rightMargin: 10
        spacing: 6

        PillIcon {
          anchors.verticalCenter: parent.verticalCenter
          iconName: "system-search"
          iconSize: 16
          iconColor: Qt.rgba(root.textColor.r, root.textColor.g, root.textColor.b, 0.55)
        }

        Item {
          width: Math.max(1, searchRow.width - 20)
          height: searchRow.height

          TextInput {
            id: search
            anchors.fill: parent
            verticalAlignment: TextInput.AlignVCenter
            color: root.textColor
            font.family: "DejaVu Sans"
            font.pixelSize: 14
            selectionColor: root.accent
            selectedTextColor: root.surface
            selectByMouse: true
            clip: true

            Component.onCompleted: text = root.query

            onTextChanged: {
              if (root.query !== text)
                root.queryEdited(text);
            }
            onAccepted: root.searchAccepted()

            Keys.onEscapePressed: function(event) {
              event.accepted = true;
              if (text !== "") {
                text = "";
                root.queryEdited("");
              } else {
                root.focusListRequested();
              }
            }

            Keys.onDownPressed: function(event) {
              event.accepted = true;
              root.focusListRequested();
            }
          }

          Text {
            anchors.fill: parent
            verticalAlignment: Text.AlignVCenter
            text: "Search"
            visible: search.text === ""
            color: Qt.rgba(root.textColor.r, root.textColor.g, root.textColor.b, 0.42)
            font.family: "DejaVu Sans"
            font.pixelSize: 14
            renderType: Text.NativeRendering
          }
        }
      }

      HoverHandler {
        cursorShape: Qt.IBeamCursor
      }
    }

    Rectangle {
      width: 1
      height: 20
      color: "#1AFFFFFF"
      anchors.verticalCenter: parent.verticalCenter
    }

    // Always-visible emergency exit, independent of search focus and of a
    // stuck wallpaper-apply process.
    PillButton {
      icon: "window-close"
      glyph: "✕"
      onClicked: root.closeRequested()
    }
  }
}
