# WallpaperPicker Rust — handoff

## Что уже работает (QML)
- `~/Data/Projects/WallpaperPicker` — Quickshell/QML, git `94d16e6`.
- Постоянный скрытый демон, `SUPER+W` toggle, `SUPER+SHIFT+W` / `run.sh close` — экстренный выход.
- Карусель coverflow, поиск `/`, цветовые фильтры, сетка, текущие обои, палитра Noctalia.
- Обои: 21 файл в `~/Data/Pictures/Wallpapers`; палитра — `~/.config/noctalia/palettes/current.json`.
- Кэш превью 900×900 JPEG, 2 воркера; RSS ~140 МБ скрытым, 200–230 МБ открытым.

## Цель Rust
- 50–90 МБ RSS, мгновенное открытие, тот же UX, без Qt/QML.
- QML остаётся запасным до parity; не удалять.

## Стек
- `smithay-client-toolkit` + `calloop` — layer-shell, Wayland, демон и IPC.
- **Рендер: `tiny-skia` (софтверный), не wgpu.** На Vega 8 VRAM уже занята панелью,
  Zen и Telegram; софтверный рендер 1920×1080 даёт меньший RSS и не конкурирует за
  VRAM. Кадр перерисовывается только по событию, не 60 раз в секунду.
- `ab_glyph` + DejaVu Sans — текст (кириллица), без Qt/QML и без cosmic-text:
  нужен только простой layout, а cosmic-text тянет лишний shaping-стек.
- `image` — превью 424×238, кэш в `~/.cache/wallpaper-picker/thumbs-rs`.
- `serde_json` — палитра Noctalia; IPC — Unix socket в `$XDG_RUNTIME_DIR`.

## MVP (2–3 дня)
1. Daemon + Unix socket: `toggle`, `open`, `close`, `ping`.
2. Layer-shell окно 1920×1080, прозрачный фон, текущая палитра.
3. Чтение `~/Data/Pictures/Wallpapers`, кэш превью, выбор текущей обои.
4. Клавиатура: `hjkl`, стрелки, `/`, `Esc`, `Enter`.
5. Применение: `noctalia msg wallpaper-set <path>`, закрытие, обновление палитры.
6. `SUPER+W` / `SUPER+SHIFT+W` в Hyprland.

## Сделано (14.11.2026)
- Каркас `rs/` (crate `wallpaper-picker`): `config`, `theme`, `wallpapers`, `text`,
  `render`, `ui`, `ipc`, `wayland`, `main`.
- Демон: layer-shell Overlay + Exclusive-клавиатура, скрыт до `open`/`toggle`,
  IPC `$XDG_RUNTIME_DIR/wallpaper-picker-rs.sock`.
- Превью 424×238 и кэш; фоновая генерация при старте демона.
- Offscreen-режим `wallpaper-picker render --out file.png` — проверка вёрстки без
  вывода окна на экран.
- Dev-shell во `flake.nix` (rustc/cargo/clippy/rustfmt/libxkbcommon/pkg-config).
- Пока нет: поиска по подстроке с вводом (есть), цветных фильтров, grid/carousel
  переключателя, темы dark/light кнопкой, анимаций, coverflow, установки в HM.

## Parity (1–2 недели)
- Coverflow-геометрия/скос, анимации 90/110/150 мс.
- Поиск с debounce, цветовые фильтры, grid.
- Превью-воркеры, фолбэк на оригинал, обработка ошибок.
- Палитра Noctalia (`primary/surface/on_surface/outline`), dark/light.
- Замер RSS/CPU; сравнение с QML; переключение только после стабильности.

## Риски
- layer-shell + wgpu на AMD Vega 8: проверить EGL/DMABUF.
- Текст и кириллица: DejaVu Sans, cosmic-text; не тащить Qt.
- IPC не должен конфликтовать с QML-демоном: разные имена сокетов/таргетов.
- Не ломать `run.sh`/`autostart.lua` до готовности Rust.
