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
- QML-паритет: полноэкранный предпросмотр обоины, капсула 841×46 со всеми
  кнопками, coverflow (боковые 135×420, текущая 900×420, скос 30), сетка 5 колонок,
  цветовые фильтры по доминирующему цвету, поиск, random/refresh/theme.
- Демон: layer-shell Overlay + Exclusive-клавиатура, скрыт до `open`/`toggle`,
  IPC `$XDG_RUNTIME_DIR/wallpaper-picker-rs.sock` (+ `status`, `quit`).
- Анимации: слайд карточек 110 мс OutCubic, кроссфейд фона 200 мс, кадры через
  `wl_surface.frame` (без таймера и без постоянной перерисовки).
- Превью 424×238 в `thumbs-rs`, полноразмерный кадр 1600×900 — в фоне; текущая
  карточка и фон используют его после загрузки.
- Offscreen: `wallpaper-picker render --out file.png` с `--grid`, `--filter`,
  `--query`, `--select`, `--width`, `--height`.
- Dev-shell во `flake.nix` (rustc/cargo/clippy/rustfmt/libxkbcommon/pkg-config).
- QML fallback: убран мягкий порог маски (0.3/0.3 → 0), sourceSize текущей карточки
  900 вместо 1920 — границы должны стать чётче.
- Пока нет: I-beam/hand-курсоров, hover-анимаций, спиннера загрузки, установки в HM.
  `SUPER+W` уже переключён на Rust; QML — запасной вариант (`../run.sh`).

## Parity (1–2 недели)
- Coverflow-геометрия/скос, анимации 90/110/150 мс. (сделано: 110 мс + фон 200 мс)
- Поиск с debounce, цветовые фильтры, grid. (сделано)
- Превью-воркеры, фолбэк на оригинал, обработка ошибок. (сделано)
- Палитра Noctalia (`primary/surface/on_surface/outline`), dark/light. (сделано)
- Замер RSS/CPU; сравнение с QML; переключение только после стабильности.

## Исправлено 15.11.2026
- **Protocol error / 100% CPU:** layer surface пересоздаётся при каждом open; буфер
  прикрепляется только после свежего configure. Раньше повторный open отправлял
  buffer без configure, Hyprland рвал соединение, демон крутился в цикле на 100% CPU.
- **Кадры при вводе:** отрисовка по frame callbacks; `schedule_redraw` запрашивает
  кадр и делает пустой commit с damage 1×1, иначе callback не приходил и на экране
  оставался старый кадр. Поиск/ховер обновляются без анимации.
- **Края карточек:** 1× растеризация + feather 1–2 px только по пикселям у края
  (альфа); убирает «вертикальные ступеньки» на скосе без 2×-кэша.
- **Анимации:** фон строится в фоновом потоке, карточки перед стартом слайда
  прогреваются, кадр 3–6 мс рендера + 3–4 мс копирования; в основном цикле
  8–10 мс на кадр вместо прежних 30–140 мс.
- **Память:** при закрытии кэши карточек/картинок/превью и shm-пул освобождаются,
  вызывается `malloc_trim(0)`. Замеры: скрыт 15,5 МБ, открыт 53,3 МБ, после
  закрытия 17,3 МБ. Noctalia целиком: 40,4 МБ, с панелью обоев 49,6 МБ.
- QML-демон (quickshell) остановлен; `SUPER+W`/`SUPER+SHIFT+W` — Rust.
- **Курсор:** `CursorShapeManager` (`wp_cursor_shape_v1`), Default/Pointer/Text
  на enter/motion; курсор больше не пропадает на layer surface.
- **Тема на лету:** `theme-mode-set` меняет режим сразу, а Noctalia пишет
  `current.json` через ~1–1,5 с. Пикер показывает целевую тему в чипе и переключает
  цвета **сразу** (эталонные fallback: light `#f9f9ff/#191b22`, dark `#11131a/#e1e2eb`),
  параллельно опрашивает mtime+`mSurface`+стабильность файла, и только потом
  `ui.reload()` + `remember_theme()` (по `Msg::ThemeReady{ok}`); закрывать окно
  больше не нужно. Повторные клики пока `theme_busy`.
- **Сетка:** колесо/тачпад двигает `scroll_row` в natural-направлении, не меняя
  выбранную обоину; ensure больше не снапит прокрутку на каждом кадре.

## Риски
- layer-shell + tiny-skia: софтверный рендер; 2× карточки кэшируются, анимации
  двигают готовые пиксели. При 4K/масштабе 2× пересчитать размеры и кэш.
- Текст и кириллица: `ab_glyph` + DejaVu Sans; без Qt.
- IPC-сокет свой (`wallpaper-picker-rs.sock`); QML-демон больше не автозапускается.
- `run.sh`/autostart переключены на Rust; QML остаётся ручным fallback.
