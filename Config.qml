import QtQuick

QtObject {
  id: cfg

  // ── Layout ────────────────────────────────────────────────────────────────
  // Logical pixels. The picker clamps everything to the current screen.

  property int sliceHeight: 420
  property int expandedWidth: 900
  property int sliceWidth: 135
  property int skewOffset: 30
  property int sliceSpacing: 6
  property int cornerRadius: 16

  property int pillHeight: 46
  property int gapAfterPill: 26
  property int bottomPadding: 34

  // ── Backdrop ──────────────────────────────────────────────────────────────

  property real backdropDim: 0.30
  property real backdropBottomShade: 0.35
  property bool previewBackground: true

  // ── Behaviour ─────────────────────────────────────────────────────────────

  property bool showFileNames: true
  property bool closeOnOutsideClick: true

  // Palette scheme used for Noctalia wallpaper colours. Matches
  // [theme].wallpaper_scheme in Noctalia.
  property string wallpaperScheme: "m3-content"

  // Limit the carousel to a sane number of cards for enormous folders.
  property int maxItems: 200

  // Empty means: ask Noctalia for wallpaper.directory, then fall back to
  // ~/Pictures/Wallpapers or ~/Pictures.
  property string forcedWallpaperDir: ""

  // ── Fallback colours ──────────────────────────────────────────────────────
  // Used only when the Noctalia/Stylix palette cannot be read.

  property color fallbackAccent: "#33b1ff"
  property color fallbackSurface: "#161616"
  property color fallbackSurfaceVariant: "#262626"
  property color fallbackText: "#f2f4f8"
  property color fallbackOutline: "#525252"
}
