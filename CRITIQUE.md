# WallpaperPicker Rust — аудит v2 (20.12.2026)

Повторный сводный аудит на **платной** модели: 8 субагентов
`opencode-go/deepseek-v4.1-flash#max`, read-only, с полным контекстом проекта.
Прошлый разбор (free-модель) этим документом заменён. Проверено статически;
живые замеры — только чтение `/proc`, `status`, `stat`, логов Noctalia.

## Статус исправлений (21.12.2026, код в рабочем дереве)

Пункты P0-1..P0-12, P1/P2 и раунды 3–4 реализованы в `rs/src` и в системе
(версия **1.0.0**), сборка release и **43 теста** (включая golden/fuzz/perf/RSS/layered)
проходят, `nix build .#default` собирает Rust-пакет и гоняет тесты; `/etc/nixos`
пересобран и переключён 21.12.2026 (gen 274, `wallpaper-picker 1.0.0`, systemd user unit active; скрытый RSS 8 МБ, после open/close до 64 МБ из-за арен glibc).

- **P0-1 (блокировки):** `Theme::load`/`wallpaper_dir`/`current_wallpaper` читают
  `current.json`/`settings.toml` файлами (без subprocess); `apply` и `theme-toggle`
  — фоновые воркеры с таймаутом 3 с (спавн+try_wait+kill); `draw_empty` больше не
  зовёт `noctalia`; `set_theme_mode` — одна команда; `fc-match` с таймаутом 600 мс.
- **P0-2 (память/воркеры):** `M_ARENA_MAX=2` в `main`; `prepare_cover` больше не
  делает лишнюю RGBA-копию для непрозрачных исходников; thumbs — один воркер с
  поколением (`thumbs_job`), full — не более одного в полёте, background — по
  generation; замеры: скрыт **7,2 МБ**, открыт **60,5 МБ** (VmHWM 76 МБ), после
  close **15,7 МБ** (было 159–220 МБ и HWM 424 МБ).
- **P0-3 (фон):** первый кадр из кэшированного превью (синхронно, без сплошного
  цвета), затем full-фон в воркере с fade 200 мс; `ThumbsReady` заменён на
  `Msg::Thumbs` (фон не сбрасывается); `reload`/`open` не обнуляют фон; stale
  `Background/Full` отбрасываются по generation; при resize кэши сбрасываются.
- **P0-4/5 (hit-test):** сетка проверяет `grid.rect`, хит плитки только внутри
  видимой области, `checked_sub`, центрирование сетки, `rows_visible` с учётом
  зазора; зазоры/правая полоса/полоса карусели — no-op; карусель хитается по
  анимированным `card_positions`; `on_motion`/Enter пересчитывают hover.
- **P0-6 (применение):** клики на Release (Press фиксирует точку, дрейф >8 px
  отменяет); одиночный клик = выбор в обеих модах; применяет Enter (в списке и
  поиске); `r`/Random выбирают случайную в предпросмотре; `Now`-пилюля в
  карусели и сетке, рамка выбранной плитки; строка подсказок внизу; фокус
  поиска сбрасывается кликами вне поля; `Shift`/модификаторы сбрасываются на
  leave/open/close.
- **P0-7 (тема):** 13 ролей палитры, `Theme: PartialEq`; `PaletteSnapshot`
  (обе ветки, mode из settings, fingerprint, degraded/errors); `fallback(mode)`;
  хардкоды render заменены на роли M3 (подложки/разделители/hover/Retry/toast/
  scrim/плитки/имена); кольцо активной точки; `blend_pixel` исправлен (одинарная
  альфа, premultiplied over); `theme_busy` приглушает чип.
- **P0-8 (переключение темы):** optimistic-переключение на точную ветку target
  из snapshot; одна фоновая `theme-mode-set`; успех/ошибка через `ThemeModeDone`
  (откат при ошибке + toast); поток-поллер 50× удалён; watcher `settings.toml`+
  `current.json` (400 мс, только stat) обновляет тему/current при внешних
  изменениях и delayed-регенерации; `theme_cache`/`instant_mode`/`themes_differ`
  удалены.
- **P0-9 (обои):** ключ кэша FNV-1a64 (путь+size+mtime нс+версия+размеры);
  атомарная запись temp+rename; cover-кроп box-фильтром без Rgba32F; alpha-
  flatten, EXIF orientation, `with_guessed_format`, `Limits`; фича `bmp`;
  скрытые/`._` отсекаются; `scan` возвращает ошибку; `load_full(path,w,h)` под
  экран, один декод, negative-cache; классификатор — гистограмма hue по площади
  с весом sat*val и порогом хроматичности, sidecar `.cat`; после reload категории
  из sidecar и не теряются; `load_thumb`/`ensure_thumb` в воркере; `Thumbs` не
  сбрасывает фон.
- **P0-10 (паника/зависания):** `elide_middle` — ранний выход + бинарный поиск по
  числу символов; `Color::hex` — ASCII-проверка; убраны `expect` в рендере/
  воркере фона (`Option`/`Result`); `frame_pending` сбрасывается на ошибках draw;
  callbacks сверяют `LayerSurface`/`WlSurface`; единый `teardown_window()` для
  close/closed/shutdown; `Daemon::new -> Result`; dispatch error не вызывает
  `exit(1)`, а завершает цикл; panic hook пишет в лог; `overflow-checks=true`.
- **P0-11 (IPC/запуск):** `flock`-lock, сокет 0600, проверка владельца runtime-
  каталога, `SO_PEERCRED`==euid, per-connection поток с лимитом 8 клиентов,
  read/write timeout 3 с и лимитом строки 4 КБ; `apply` валидируется
  (canonicalize, внутри каталога обоев, поддерживаемый файл); клиентские таймауты,
  пустой ответ = ошибка; `run_client` не спавнит демон при неизвестной команде,
  stderr демона в `~/.local/state/wallpaper-picker/daemon.log`; graceful quit:
  ответ, остановка цикла, teardown, удаление сокета; `serve` после `Daemon::new`.
- **P0-12 (сборка/доки/тесты):** `flake.nix` собирает Rust-пакет
  (`buildRustPackage`, `--locked`, `doCheck`, 43 теста) и `qml-picker` отдельно;
  `rs/run.sh` больше не собирает debug и передаёт все аргументы; обновлены
  `rs/README.md`, `RUST_HANDOFF.md` (historical-заметка), пометка в корневом
  README; 32 unit-теста проходят (`cargo test` и Nix build), `flake.lock` обновлён на nixpkgs 23bf328 (16.12.2026), версии Cargo/flake — 1.0.0.
  **Сделано 21.12.2026 06:35:** в `/etc/nixos/flake.nix` добавлен path-вход
  `wallpaper-picker` (follows nixpkgs), `flake.lock` обновлён; HM-модуль
  `user/programs/wallpaper-picker.nix` ставит пакет и включает
  `wallpaper-picker.service` (`PartOf/After/WantedBy=graphical-session.target`,
  `After/Wants=noctalia.service`, `Restart=on-failure`, `RestartSec=2`, `Nice=5`,
  PATH с noctalia/coreutils/fontconfig, `MALLOC_ARENA_MAX=2`); `profile.lua`
  вызывает `wallpaper-picker`, запуск daemon из `autostart.lua` убран.
  `make build`/`switch` прошли, сервис active (PID 1004425, VmRSS ~7 МБ),
  сокет 0600, IPC `status` отвечает. Поведение/флаги описаны в `rs/README.md`.
- **P1 (сделано 21.12.2026, раунд 2):** поиск — выделение мышью/drag и клавиатурой, буфер, Ctrl-шорткаты, словные удаления, клик по позиции, очистка `✕`, debounce 100 мс через calloop-timer, лимит 256, ensure-visible после rebuild/reload/фильтра; клавиатура — `?` панель подсказок, `h/j/k/l` в сетке, Home/End/PgUp/PgDn в обеих модах, Shift+стрелки в сетке не меняют цвет; UI — hover-анимации (120 мс), анимация кольца выбранной точки (180 мс), тултипы, спиннер загрузки, toast с авто-скрытием 4 с; фон и full-кадры в физическом размере, `scale_factor_changed` + `preferred_buffer_scale` (1..4) + `--scale` в offscreen; watch каталога; negative-cache ошибок полного кадра/превью (сбрасывается reload/trim), ошибки в UI; производительность — кэш глифов/ширин/элизии, кэш карточек/плиток на числовых id, O(9) visible/hit, переиспользуемый `frame_buf`, AVX2/SSE2 swizzle `Argb8888`, векторный u16 fade, построчный `blit_card`, prewarm карточек, финальный кадр анимации, `configure` без лишнего draw; `--bench` включает render + ARGB swizzle и печатает формат/масштаб; логи с уровнями `[INFO]/[WARN]/[ERROR]`; `status` расширен (`scale`, `text_cache`, `thumb_errors`, `decode_failed`); `reload` возвращает ошибку скана; `trim` чистит кэши/full/negative-cache.
- **P2 (сделано 21.12.2026, раунд 2):** golden PNG (карусель/сетка, `WP_BLESS_GOLDEN=1` для перегенерации), perf-тест бюджета рендера, RSS-бюджет в тесте + `rs/scripts/rss-check.sh` для живого юнита, fuzz-тесты `Color::hex`/`elide`/`ipc::parse`, CI `rs/scripts/ci.sh` (fmt + clippy `-D warnings` + 43 теста) и `.github/workflows/ci.yml`; `theme-health.py` проверяет все 13 ролей M3, `settings.toml` mode против IPC и расхождение config-дефолта; QML — отдельный пакет `qml-picker` (legacy).
- **Раунд 3 (21.12.2026, после вопроса «доделаем всё?»):** дробный `wp_fractional_scale_v1` + `wp_viewporter` (render_scale = scale120/120, viewport source/destination, fallback на integer `preferred_buffer_scale`; offscreen `--scale 0.5..4`); библиотека обоев — избранное (`f`, ★ на карточке/плитке, `#fav`), теги (`t` модальный редактор, `#tag` в поиске, нормализация, `library.json`), сортировка (`s`: A-Z/Z-A/recent/favorites); кэш слоёв `content_cache` + `bar_cache` с offset-guard и damage regions (bar/hint/tooltip/toast копируются в SHM и `damage_buffer` частично; fallback `WP_DAMAGE=0`); исправлен баг кэша глифов (кэш был привязан к абсолютной позиции первого рендера); 39 тестов включая layered-vs-full и damage fallback; golden пересобран. Git: создан публичный `https://github.com/ISP-Michael/WallpaperPicker`, `main` запушен, локальный бэкап-бандл; `/etc/nixos` интеграция закоммичена локально (`691cfc0`, gen 273, switch 12:53, PID 1439394, скрытый RSS 8 МБ).
- **Раунд 4 (21.12.2026):** UI zoom 1.25× (логический canvas 0.8×, рендер scale ×1.25 — крупнее капсула/текст/плашки без потери чёткости; `--scale` и golden пересчитаны; `ui_canvas_size` гарантирует согласованный физический canvas в т.ч. при fractional 1.25/1.5); плавная прокрутка сетки 160 мс OutCubic (`GridScrollAnimation`, визуальный offset строк, клип по grid.rect, `Scene.grid_scroll` в content key); аудит раунда нашёл и исправил: glyph-кэш был привязан к абсолютной позиции первого рендера (теперь относительные координаты — иначе при крупном UI/скролле глифы уезжали), bar_cache при дробном масштабе обрезался по floor/ceil без subpixel-origin (теперь origin floor + offset guard, layered-vs-full снова ≤2), несогласованность 1 px canvas при display 1.25×UI_ZOOM, удалён мёртвый `visible_range`.
- **Раунд 5 (21.12.2026, аудит субагентами):** исправлено по находкам read-only аудита: `ensure_grid_visible` клампит `scroll_row` после сужения фильтра; upward grid-анимация стартует от `floor(visual)` (без пропуска строк); звёздочка избранного клипается к `grid.rect`; hit-test сетки использует визуальный offset анимации; `grid_scroll_target` синхронизируется при смене fractional/integer масштаба; модалки (`tag_edit`/`help`) блокируют клики/колесо/клавиши позади; `ContentKey` учитывает empty-filtering текст; ошибки сохранения `library.json` больше не перекрываются success-toast; `Scene.animating` включает grid-scroll; `render --grid` строит layout на zoomed UI canvas; fractional path требует и `wp_fractional_scale_v1`, и `wp_viewporter`; bar_cache очищается при отказе; stale thumb entries фильтруются по текущему `cache_key`; порог подсказки 576 UI (видна на 800×600/720×1280); клик по `✕` поиска снова работает (не стартует drag); Noctalia night light настроен встроенно: `location.custom_schedule=true`, sunrise 07:00/sunset 20:00, `nightlight.enabled=true`, 4000K/6500K — добавлено в HM `user/programs/noctalia/default.nix` (временная OpenCode-автоматизация удалена после выяснения, что сервисный shell без Wayland-env, а override эфемерен). Nix-сборка теперь запускает golden-тесты (DejaVu/fontconfig в build), 43 теста проходят и в sandbox.
- **Осознанно не сделано (и почему):** IME/виртуальная клавиатура — нужен отдельный text-input/virtual-keyboard протокол и CJK-fallback шрифт, на ноутбуке с физической клавиатурой без тачскрина on-screen клавиатура не нужна; мультимонитор — одна overlay-поверхность на активном выходе, per-monitor выбор/расписание (автосмена обоев по таймеру) и просмотрщик — только по запросу; `--bench` не включает SHM attach/commit/fade/декоды (софтверный tiny-skia оставлен осознанно, 0% CPU в простое).

## 0. Что изменилось по сравнению с первым (free) разбором

**Подтвердилось полностью:**
- синхронные `noctalia`/`fc-match` и декоды в event loop'е (включая
  `draw_empty` → `wallpaper_dir()` на каждом кадре);
- вспышка сплошного цвета при open/ThumbsReady/reload и фон из превью
  424×238 вместо full-кадра;
- баги hit-test сетки (клик под сеткой применяет невидимые обои, зазоры
  закрывают пикер), hit-test карусели по target вместо анимации;
- `elide_middle` (бесконечный цикл), `Color::hex` (паника на не-ASCII),
  двойная альфа в `blend_pixel`, `expect` на размерах;
- обои: `resize_exact`, потеря альфы, EXIF, `bmp` без фичи, коллизии ключа
  кэша, неатомарная запись, классификация по одному блоку 4×4, Gray после
  Refresh, `load_full` 1600×900, вечный ретрай при ошибке;
- тема: 3 команды, перезапись `color-scheme`, `theme_busy`, 50× polling,
  `instant_mode`, `theme_cache`, `themes_differ` без `mode`;
- IPC: один клиент вешает accept-поток, нет таймаутов/лимита строки/прав,
  `run_client` считает пустой ответ успехом, нет тестов, flake собирает QML.

**Исправлено/уточнено (важно):**
- **Шаблон палитры исправен.** `picker-palette.json` использует `.dark` /
  `.light`, и `current.json` после смены обоев содержит разные ветки по 13
  ролей. Проблема не в шаблоне, а в том, что Noctalia **не переписывает**
  файл, если результат не изменился (в логе: `template picker_palette
  unchanged; skipping post hook`). Поэтому условие успеха `toggle_theme`
  (`mtime > old`, `changed`, `stable`) ломается: после переключения mode
  файл может не тронуться → 2,5 с, 50 subprocess, `ok=false`, а в UI
  навсегда остаются цвета `instant_mode`.
- **`instant_mode` не совпадает с реальной палитрой.** Захардкоженные
  light `#0058bd/#f9f9ff` и dark `#adc6ff/#11131a` — от старых обоев;
  сейчас (палитра от 2D-обоев) light `mPrimary #00696e / mSurface #f5fafa`,
  dark `#6ce8ef / #0f1415`. При переключении темы цвета сначала прыгают на
  «заглушку», потом (если повезёт) на реальные. Нужно брать точную ветку
  target из уже прочитанного `current.json` (обе ветки там есть), а не
  хардкод.
- **Память — не «стабильно 15 МБ».** В ходе аудита у скрытого демона
  наблюдались `VmRSS` 158→220 МБ (4 arena-маппинга glibc по ~50 МБ) и
  `VmHWM` 424 МБ, а через некоторое время снова 7 МБ. `malloc_trim(0)` в
  `close()` не гарантирует возврат арен воркеров. Это пики от
  потоков/декодов, а не «утечка навсегда», но цель 15–20 МБ в скрытом
  состоянии не выполняется стабильно.
- **Живой SHM-формат — `Argb8888`**, а не `Abgr8888`: на каждом кадре идёт
  попиксельный swizzle R↔B, а не memcpy.
- **`image` 0.25 `resize_exact` создаёт промежуточный `Rgba32FImage`**
  (16 байт/пиксель): для 5120×2880 в `load_full` это ~74 МБ сверх декода
  (~44 МБ); одна загрузка — до ~120 МБ transient, три потока — до
  ~350–400 МБ.
- **Найдено новое и важное:** неверное направление колеса в карусели
  относительно QML/сетки; колесо работает над капсулой; `wheel_accum` не
  сбрасывается на cooldown; repeat-события `g/r///Esc`; `Focus::Search`
  остаётся после кликов по точкам/теме/refresh; `Shift` залипает;
  RTL/не-ASCII; `rebuild` сбрасывает `scroll_row` и теряет выбор при пустом
  фильтре; `row - scroll_row` underflow в debug; `closed()` не чистит
  память; `frame_pending` залипает при ошибке `draw()`; stale Wayland
  события не сверяют поверхность; `ipc::serve` публикует сокет до
  готовности `Daemon`; `run.sh` может запустить устаревший debug-бинарь и
  собирает debug из автозапуска; stderr демона уходит в `/dev/null`;
  fallback-пути шрифтов в `text.rs` не существуют.

**Живые данные на момент сверки (20.12 20:42 MSK):**
PID 3394, `target/release/wallpaper-picker`, `status`: `visible=false`,
`items=18`, `filtered=1`, `selected=0`, `current=.../09-purple-peaks.jpg`,
`theme=dark`, `format=Argb8888`; `VmRSS 7,1 МБ`, `VmHWM 424 МБ`, Threads 2.
Сокет `/run/user/1000/wallpaper-picker-rs.sock` — `srwxr-xr-x` (0755).
`settings.toml`: `mode = "dark"`, `[wallpaper] directory =
"/home/Michael/Data/Pictures/Wallpapers"`. Во время аудита пользователь сам
менял обои/тему/фильтр (12-teal-aurora → 09-purple-peaks), поэтому часть
снимков subagent'ов могла отличаться.

---

## 1. P0 — ломает доверие, вешает или портит данные

### P0-1. Event loop блокируется внешними процессами и декодами
- `Theme::load()` (theme.rs:208-213) синхронно зовёт `noctalia msg
  theme-mode-get` без таймаута; `wallpaper_dir()` — `config-get`;
  `current_wallpaper()` — `wallpaper-get` (config.rs:48-100). На каждом
  `open`/`reload` — **3 последовательных процесса** до первого кадра, плюс
  `load_thumbs()` (синхронный декод и классификация всех превью) и
  `fc-match` ×2 на старте.
- `apply()` (wayland.rs:435-451) → `noctalia msg wallpaper-set` синхронно в
  event loop, без таймаута. Зависшая Noctalia = мёртвый пикер (Esc/close не
  работают, IPC отвечает «daemon did not answer» через 15 с).
- `toggle_theme()` (wayland.rs:1129-1202) → `set_theme_mode` = **3
  синхронные команды** (`theme-mode-set`, `color-scheme-set wallpaper
  m3-content`, `templates-apply`); вторая затирает выбранный источник
  палитры, третья дублирует авто-работу Noctalia. Потом поток делает до 50
  `theme-mode-get` за 2,5 с.
- `draw_empty()` (render.rs:728) → `config::wallpaper_dir()` → subprocess
  `noctalia` **на каждый кадр/движение мыши** при пустом результате.
- **Фикс:** читать `current.json` (обе ветки + 13 ролей) и `settings.toml`
  (`[theme].mode`, `[wallpaper] directory`, `[wallpaper.last] path`) из
  файлов без subprocess; кэшировать в `PaletteSnapshot`/`Daemon`; все
  `noctalia`-команды — в фоновом runner'е с `Command::spawn` +
  `try_wait`/kill по таймауту 1–2 с и результатом через канал; в
  `draw_empty` передавать путь из состояния; не спавнить процессы в
  рендере; `toggle_theme` — одна команда `theme-mode-set target`.

### P0-2. Память и воркеры: detached-потоки, пики 424 МБ, тяжёлый ресайз
- Каждая задача — новый `std::thread::spawn` (`spawn_thumbs`,
  `start_background_build`, `request_full_image`, поток темы, поток на
  IPC-клиента), без пула, отмены, поколений и join. На каждый `draw`
  может спавниться поток (full/bg), на `open`/`reload` — дубли thumbs-потока.
- Живые замеры: `VmHWM 424 МБ`, скрытый RSS прыгал 159→220→7 МБ; арены
  glibc от завершившихся воркеров удерживали память, `malloc_trim(0)` в
  главном потоке её не возвращал. `Daemon::new()` ещё и грузит все превью
  скрытым (при 100 обоях 40 МБ, при 10 000 — ~4 ГБ).
- `load_full` декодирует 4K/5K целиком, затем `resize_exact` создаёт
  `Rgba32FImage` (5120×900×16 ≈ 74 МБ), до 3 потоков одновременно.
  `ensure_thumb` на 4K — ~50–65 МБ transient на файл.
- **Фикс:** bounded worker pool (library — 1 поток, image — 1–2, commands —
  1, theme watcher — 1), `JobId {epoch,id}` + `CancelToken` в каждом
  сообщении; `close/teardown/reload` инкрементируют epoch, stale-результаты
  отбрасываются; не грузить все превью заранее, LRU-бюджет; заменить
  `resize_exact` на кроп источника + `thumbnail`/целочисленный box-даунскейл
  (без Rgba32F); `catch_unwind`/RAII-guard в воркерах; для арен —
  `MALLOC_ARENA_MAX=2` в unit/обёртке или mimalloc/jemalloc с decay и
  проверкой RSS; замерять VmHWM.

### P0-3. Вспышка фона и мыльный фон
- `open()` ставит `background=None` (wayland.rs:402), первый `draw()`
  рисует сплошной `theme.surface`; `Msg::Background` приходит позже без
  fade (`old=None`).
- `Msg::ThumbsReady` и `reload_items` вызывают `invalidate_background()` →
  снова сплошной цвет и фон заново. `ensure_background` при пустом фильтре
  (`selected_path() == None`) обнуляет фон.
- Фон всегда из `thumbs` 424×238 (`start_background_build`:753),
  растянутый на весь экран (×4,5–9, bilinear). `FullImage` обновляет только
  карточку; фон не пересобирается. `Msg::Background` сохраняет текущие
  `self.width/height`, а не размеры pixmap'а; нет generation/key — после
  resize/смены темы может прийти и остаться устаревший фон.
- **Фикс:** не обнулять фон до готовности нового (кроме close/пустого
  каталога); первый кадр — синхронно из кэшированного фона/превью (или
  держать фон между open/close), затем апгрейд из full с fade; `FullImage`
  для выбранного запускает пересборку фона из full; `BackgroundKey {path,
  asset_key, width, height, theme_version}` + generation, принимать только
  актуальный; заменить `invalidate_background` на refresh с fade.

### P0-4. Hit-test сетки
- `tile_rect` (ui.rs:132-146) не режет плитку по `grid.rect.bottom()`, а
  `hit()` (611-628) не проверяет, что точка в `grid.rect`. Клик в нижнюю
  пустую полосу под сеткой (на 1366×768 y=718..767, на 1920×1080
  y=1030..1080) возвращает `Hover::Tile` и **сразу применяет невидимую
  обрезанную плитку** (например (100,730) → index 15) и закрывает пикер.
- Клик в 12-px зазор между плитками или в правую 60–64-px полосу внутри
  `grid.rect` → `Hover::None` → `close()`. `grid.rect` визуально смещён
  влево на ~31 px (плитки не центрированы). `rows_visible` не учитывает
  зазор: на 800×600 4 строки влезают, а считается 3.
- `row - self.scroll_row` (usize) при `scroll_row>0` и курсоре выше сетки
  даёт underflow (паника в debug, мусор в release).
- **Фикс:** в `hit` сначала `grid.rect.contains(x,y)`; хит считать по
  пересечению `tile_rect` с `grid.rect`; `checked_sub`/`saturating_sub`;
  клики внутри `grid.rect` мимо плиток — no-op, не закрывать; центрировать
  сетку; `rows_visible` считать с учётом tile_h/зазора; тесты.

### P0-5. Hit-test карусели: target vs анимация
- `CarouselLayout::contains` (ui.rs:110-119) считает по `card_x(delta)`
  (целевая позиция), а рисуется карточка по `card_positions()` из
  `card_anim` (110 мс). В течение 110 мс после шага клик/ховер попадают в
  другую карточку; клик в центр (960,559) после `→` применяет уже новую
  обоину, хотя визуально там ещё старая. Клик в 35-px зазор между
  скошенными карточками → `Hover::None` → закрытие.
- **Фикс:** hit-test/hover карусели по фактическим `card_positions` (или
  блокировать клики на время анимации); зона карусели — контентная, мимо
  карточек не закрывать; hitting по скруглению (или осознанно inset).

### P0-6. Клик применяет на Press; click-through; ловушка применения
- `PointerEventKind::Press` → `on_click` (wayland.rs:1523-1527), `Release`
  не обрабатывается. Одиночный клик по выбранной карточке (а при open
  выбрана текущая обоя) → `apply + close`; клик по плитке → `apply + close`
  в один клик. Двойной клик не реализован: первый Press уже уничтожил
  surface, второй уходит в окно под пикером (click-through).
- Нет кнопки/подсказки «Применить»; ★ читается как «избранное», а не
  «сейчас»; в сетке маркера текущих обоев нет; выбранная плитка отличается
  только dim (0 vs 17 vs 51 из 255).
- **Фикс:** Press только фиксирует цель, действие — на Release (если
  указатель на той же цели); одиночный клик = выбор/предпросмотр в обеих
  модах; применение — Enter и/или явная primary-кнопка «Применить»
  (опционально двойной клик с таймером, без click-through); `★` → бейдж
  `Now`/`✓` на большой карточке и в сетке/боковых; выбранная плитка —
  рамка 2 px `primary`, hover — лёгкая подсветка; `r`/Random — выбрать
  случайную в предпросмотре (не применять/не закрывать) или явно
  подтвердить.

### P0-7. Светлая тема и `blend_pixel`
- 6 из 13 ролей (`Palette`), `on_surface_variant`/`outline` не используются;
  `instant_mode`/`Theme::default` захардкожены; fallback при light нет
  палитры → тёмные цвета с чипом Light; отсутствие ветки подменяется
  противоположной (`doc.light.or(doc.dark)`).
- Хардкоды в `render.rs`: разделители/чипы/поиск/hover/Retry — белый alpha
  20/26 на `surface #f5fafa` (≈1.00–1.01:1, невидимы); `All #E5E7EB` ≈1.18,
  Yellow 1.83, Green 2.17, Cyan 2.31, Orange 2.67; точка light-темы
  `#FFB74D` ≈1.65; нет подложки label; toast `#2a0f14/#ff8a80/#ffb4ab`;
  имена `#E8FFFF`; чёрные scrim/градиенты и pill в обеих темах.
- `text::blend_pixel` (text.rs:143-178) умножает альфу дважды
  (`color * a² * coverage`): placeholder 0.42 → ~0.18, контраст ~1.4:1;
  иконка 0.55 → 0.30.
- **Фикс:** 13 ролей + `Mode`/`PartialEq`; строгая ветка по mode и
  `fallback(mode)`; убрать `instant_mode` из основного пути; заменить
  хардкоды на роли (`on_surface` alpha 0.08–0.14 для подложек/hover,
  `outline` для разделителей, `surface_variant` для Retry/поиска,
  `error/on_error` для toast, `surface`/`on_surface` для pill/имен);
  кольцо/галка у выбранной точки; контраст точек ≥3:1; scrim по режиму;
  исправить `blend_pixel` (premultiplied over).

### P0-8. Переключение темы и синхронизация с Noctalia
- 3 синхронные команды (см. P0-1); успех ждётся по `mtime > old &&
  mSurface != old && stable`, но `theme-mode-set` часто не переписывает
  `current.json` (skip-if-unchanged), поэтому `ThemeReady{ok:false}` и
  `theme_busy` может залипнуть (поток-поллер, 50 subprocess, нет отмены).
- `ok=false` молча оставляет заглушку; при `close()`/`open()` `theme_busy`
  не сбрасывается. `remember_theme()` до присвоения новой темы; `theme_cache`
  не инвалидируется при apply/смене обоев/внешних изменениях.
- `themes_differ` не сравнивает `mode`/alpha, порог 6; при `false` нет
  `schedule_redraw`. `ThemeReady` вызывает `clear_cache` и
  `refresh_background` даже когда фон от темы не зависит (и может
  запустить `build_background(0,0)` в скрытом неоткрытом демоне → паника
  воркера).
- Внешние переключения темы/обоев (панель Noctalia, скрипт) при открытом
  пикере не отслеживаются.
- **Фикс:** читать `settings.toml` (`[theme] mode`) + `current.json` (обе
  ветки) файлами; optimistic-переключение на точную ветку target из
  snapshot; в фоне одна `theme-mode-set target` с таймаутом; успех — по
  `settings.toml mode == target`, не по mtime палитры; calloop-таймер
  watcher (250–400 мс, stat+hash, только при visible) обновляет тему/цвета
  при внешних изменениях и delayed-регенерации после apply; `PaletteSnapshot`
  с fingerprint вместо `theme_cache`; сравнивать тему точно (`PartialEq`);
  `remember_theme`/`instant_mode`/`palette_surface` убрать; при ошибке —
  откат и toast.

### P0-9. Пайплайн обоев
- **Refresh ломает категории:** `ui.reload()` создаёт `Item{classified:false,
  category:9}`, `load_thumbs` пропускает пути, уже лежащие в `thumbs`
  → у всех Gray, цветовые фильтры пусты до перезапуска.
- **Ключ кэша:** ASCII-санитайз + mtime в секундах (кириллица/пробелы →
  коллизии; `a b.jpg` = `a_b.jpg`; смена в ту же секунду не инвалидирует;
  не-UTF8 → `wallpaper-<stamp>`; длинное имя > NAME_MAX); старые превью не
  чистятся.
- **Генерация:** `resize_exact(424,238)` искажает не-16:9; `to_rgb8()`
  теряет альфу; EXIF orientation не применяется; `image::open` — формат
  только по расширению (нужен `with_guessed_format`); лимитов декода нет;
  `bmp` в EXTENSIONS, но фича не включена; запись неатомарная, `is_file()`
  = готово (битый кэш застревает навсегда); quality 75 вместо 86; дубли
  потоков.
- **Классификация:** максимум одного 4×4 блока → акцент/логотип побеждает
  доминирующий цвет (на 18 файлах у 11 категория не совпала с
  доминирующей); пороги (magenta 300→Purple, navy v<0.12→Gray и т.д.);
  не кэшируется на диск, пересчитывается на каждом open.
- **`load_full`:** фиксированные 1600×900 + центральный кроп 16:9 (мыло на
  1080p/4K, двойной кроп на 16:10/21:9); `resize_exact` на экстремальных
  аспектах → гигабайты (OOM); полный декод 4K/5K в 3 потока; `to_rgba8`
  даёт straight alpha, а tiny-skia ждёт premultiplied; ошибка не
  кэшируется → поток на каждом кадре; `image_loading >= 3` блокирует
  выбранный; после close `image_loading` не чистится.
- **Фикс:** единый `AssetKey {path, mtime_ns, size, version}`; превью
  640×360 или 424×238 через cover-кроп (`resize_to_fill` с предварительным
  кропом источника), flatten alpha на `#101014`, q86 JPEG, temp+rename,
  sidecar `.cat` для категории (версия классификатора в ключе); OKLab
  hue-гистограмма/кластеры с весами по площади и хроме; `load_full(path,
  w, h)` под размер экрана, `decode_bounded` (`ImageReader`
  `with_guessed_format`, `Limits` max_dim/pixels/alloc, orientation,
  flatten/premultiply), один-два потока с latest-wins и negative-cache;
  включить `bmp` в `image`; скан: скрытые/`._` отсечь, `to_string_lossy`
  для имени, ошибки в `Result`, сортировка по предвычисленному ключу;
  чистить `thumbs/images/cards` по ключу при reload.

### P0-10. Паники, зависания и Wayland-гонки
- `elide_middle` (render.rs:1150-1190): при `width("…") > max_width`
  (ширина < ~120–360, отрицательный max_width) `left=0`/`right=1` →
  `keep_left=0`, `keep_right=0` → **бесконечный цикл 100% CPU**; вдобавок
  `chars[..keep_left]` всегда пуст — префикс не сохраняется.
- `Color::hex` (theme.rs:18-27): срезы `&value[0..2]` после `len()==6` в
  байтах → паника на 6-байтной не-ASCII строке из JSON палитры.
- `Pixmap::new(...).expect` (render.rs:138,189,810,916), `Mask::new`
  (625), `SkRect::from_xywh(...).expect("toast rect")` (778),
  `SlotPool::new(...).expect` (wayland.rs:393), `PathBuilder::finish()
  .expect` (1055,1100): паники на `--width 0`, скрытом theme-toggle
  (width=0 → фон-воркер), сбое shm.
- `frame_pending` залипает навсегда, если `request_frame()` уже вызван, а
  `draw()` вернулся на ошибке `create_buffer`/`attach_to` (request_frame
  стоит до проверок) — UI застревает до переоткрытия.
- `closed`/`configure`/`frame` не сверяют `LayerSurface`/`WlSurface` с
  текущим: запоздавшее событие старой поверхности может закрыть новую или
  сбить `frame_pending`. `closed()` не чистит pool/images/thumbs/cards/
  background/image_loading.
- `Daemon::new`/Wayland bind через `.expect` — паника на несовместимом
  композиторе без сообщения (stderr = /dev/null). `Scheme::dispatch_pending`
  → `process::exit(1)` без teardown/удаления сокета.
- **Фикс:** `elide_middle` — ранний выход + бинарный поиск с лимитом
  итераций и корректным префиксом/суффиксом; `Color::hex` — ASCII-проверка
  байт; убрать `expect` из runtime (Result + сообщение/лог); `draw() ->
  Result`, запрашивать frame только после успешного commit, ошибки
  сбрасывают состояние + таймер-retry; проверять surface/layer identity;
  единый `teardown_window()` для `close/closed/quit`; panic hook + лог в
  `$XDG_STATE_HOME/.../wallpaper-picker.log`; `overflow-checks = true` в
  release.

### P0-11. IPC, запуск и диагностика
- `ipc::serve` — один accept-поток, `handle_client` читает `read_line` без
  таймаута/лимита: молчащий клиент блокирует все IPC навсегда; строка без
  `\n` растит память; каждый клиент ждёт `recv_timeout(15s)` последовательно.
  `send()` без таймаутов; пустой ответ (EOF при падении демона)
  `report_reply` считает успехом (exit 0).
- Сокет в `$XDG_RUNTIME_DIR` с правами 0755, без `SO_PEERCRED`; при
  отсутствии/пустом/относительном `XDG_RUNTIME_DIR` — `/tmp` или cwd;
  `exists → connect → remove → bind` — гонка (можно удалить живой сокет);
  `run_client` спавнит демон при любой ошибке, stderr→/dev/null, ждёт 5 с;
  нет `flock`/systemd; `Daemon::new` идёт после `ipc::serve` (сокет уже
  торчит, а демон ещё не готов).
- `Cmd::Quit`: reply, `sleep(50ms)` в event loop, `process::exit(0)` —
  сокет не удаляется, ответ может не дойти, воркеры убиваются посреди
  записи. `apply <path>`: `trim_matches('"')`/trim портит пути, нет
  проверки файла/каталога/`-`/`\n`, путь передаётся без `--`; `args()`
  паникует на не-UTF-8.
- **Фикс:** один lock-файл/`flock`; bind сокета только после готовности
  Wayland; `XDG_RUNTIME_DIR` только абсолютный и проверенный, иначе
  ошибка/`/run/user/$uid`; `umask 077`+`chmod 0600`; `SO_PEERCRED` == uid;
  per-connection поток с лимитом (4–8 клиентов), `set_read_timeout/
  write_timeout` 2 с, лимит строки 4–8 КБ; для `apply` — канонизация,
  `is_file`, каталог обоев, отклонение `-`/управляющих; клиентские таймауты,
  пустой ответ = ошибка; graceful `quit` через остановку calloop и общий
  teardown; panic hook + stderr в лог-файл.

### P0-12. Куда это всё ставится: Nix, запуск, тесты, доки
- `flake.nix` собирает QML-обёртку (`qs`), Rust-пакета нет; `flake.lock`
  от 11.11.2026; бинарь в `rs/target` не gcroot'нут; `profile.lua` хардкодит
  `~/Data/Projects/WallpaperPicker/rs/run.sh`; systemd user unit нет;
  `rs/run.sh` при отсутствии бинаря запускает `nix develop -- cargo build`
  (**debug**!) из автозапуска, не проверяет свежесть, теряет доп. аргументы;
  debug-бинарь старше последних правок.
- stderr демона — `/dev/null`; ошибки/паники не видны; `Cmd::Status` —
  свободная строка, `theme-toggle`/`reload` всегда отвечают `ok` даже при
  ошибке/занятости; `Cmd::Trim` только `malloc_trim`, не чистит кэши.
- Документация: `rs/README.md` (`ui.theme.cache[mode]`, «фон 1600×900»,
  «печать — поиск», «скан мгновенный», «плитки 16:9» — фактически ~1.5,
  замеры 15,5/53/17 МБ), `RUST_HANDOFF.md` (hash, MVP, «2× карточки»,
  «фон из full», «нет курсоров»), корневой README (QML как основной).
  Мёртвый код: `CARD_SCALE`/`downsample_2x`, ветка `prewarm_cards`,
  `Theme::outline/on_surface_variant` не в рендере; `wallpapers.rs:107`
  не отформатирован.
- **Фикс:** `rustPlatform.buildRustPackage` в `flake.nix` (src `./rs`,
  `cargoLock.lockFile`, `--locked`), `packages.default` — Rust, QML —
  `qml-picker`; установка в HM + systemd user service (`PartOf/After/
  WantedBy=graphical-session.target`, `After/Wants=noctalia.service`,
  `Restart=on-failure`, `RestartSec=2`, PATH с noctalia/fontconfig,
  `MALLOC_ARENA_MAX=2`); `profile.lua` → `'wallpaper-picker'`; убрать
  запуск daemon из `autostart.lua`; `run.sh` — только exec готового
  бинаря с `"$@"`; panic hook + лог; тесты (см. §4); переписать README/
  handoff; закоммитить правки.

---

## 2. Детали по направлениям

### Архитектура и жизненный цикл
- Бинарный крейт без `lib.rs`; `wayland.rs` 1564 строки смешивает
  Wayland, IPC, потоки, тему, бизнес-логику; `render_cli` разошёлся с
  демоном (фон из full vs thumb) — офскрин-проверка маскирует баг.
- `close()`/`closed()`/`open()` чистят разное: `closed()` не очищает
  pool/images/thumbs/cards/background/image_loading; `close()` не чистит
  `image_loading`/`theme_busy`; `open` не чистит `images/image_loading`.
- Все `Msg` без generation; stale `Background/FullImage/ThemeReady/
  ThumbsReady` принимаются; `image_loading/background_building/theme_busy`
  залипают при панике/потере сообщения; `thread::spawn` паникует при
  отказе ОС.
- `ensure_layer` с `output=None`, fallback от последнего любого output;
  `scale_factor_changed`/`surface_enter/leave`/`output_destroyed` пустые;
  нет `set_buffer_scale`/fractional-scale → HiDPI мылит, мультимонитор не
  определён. `SlotPool::new(1920*1080*4)`, на 4K растёт до ~33–41 МБ и не
  сжимается; `fallback=(1920,1080)`; `stride=width*4` (редкий overflow).
- `schedule_redraw` делает пустой commit 1×1 → лишний vblank (2 кадра
  задержки ввода ~17–33 мс); при отсутствии frame callback
  `frame_pending` залипает без таймера.
- `configure` вызывает `draw()` без сброса `needs_redraw`/`frame_pending`
  и без проверки поверхности → возможен двойной draw/устаревшие события.
- `ensure_layer` только в `open`; README утверждает обратное.
- **Целевая структура:** `lib.rs` + `app` (состояние/переходы без I/O и
  Wayland-типов), `platform::wayland` (перевод событий SCTK в AppEvent,
  проверка gen/surface, рендер Scene), `platform::ipc` (транспорт,
  SO_PEERCRED, таймауты), `workers` (WorkerPool/JobId/epoch/cancel),
  `domain::{library, theme, background}`, `ui`, `render`, `config`.
  Главный поток — единственный владелец состояния; воркеры возвращают
  `Result` с `JobId`; у каждого задания дедлайн; `WindowState` и
  `teardown_window()` — единственный путь смены окна/кэшей.

### Рендер, память, скорость
- Живой `Argb8888` → swizzle R↔B по 2,07 млн px на каждый кадр (~0,8–2,5
  мс); при `Abgr8888` был бы memcpy. Рендер напрямую в SHM-слот
  (`PixmapMut::from_bytes`) возможен только для `Abgr8888`; для `Argb8888`
  — векторизованный свап (u32/SIMD) или рендер с перестановкой.
- `Pixmap::new(1920,1080)` каждый кадр (8,29 МБ zeroing, ~0,3–1,0 мс) +
  `copy_opaque` фона 8,3 МБ + `blit_card` попиксельно (9 карточек ~3,3 МБ,
  ~0,3–1,2 мс). `blend_opaque` fade: скалярно 8,3 млн операций/кадр
  (~2–5 мс × 12 кадров).
- Сетка: `Mask::new(width,height)` (2 МБ, на 4K 8 МБ) **каждый кадр**,
  даже при пустом `filtered`; 15–20 плиток × `round_rect` + bilinear
  `Pattern` (highp f32, не lowp) + `LinearGradient::new(vec![...])` +
  `elide_middle` + текст каждый кадр. Оценка: 6–15 мс/кадр.
- Текст: `ab_glyph` каждый глиф парсит контур и создаёт
  `Rasterizer::new` (`vec![0.0; w*h+4]`) на каждый глиф каждый кадр;
  `blend_pixel` скалярный f32; `elide_middle` с `Vec<char>`/`String` на
  итерацию; `text.width` пересчитывает кернинг. В сетке 150–250 глифов/кадр.
- Карточки: `CardKey` содержит `PathBuf`, `hovered`, но не размеры/тему;
  hover пересоздаёт карточку (`build_card` + `feather_edges` с
  `to_vec()` всей 1,5 МБ текущей карточки и 9-соседним обходом 378 тыс.
  пикселей); `prewarm_cards` греет только `delta==0`, остальные 8 строятся
  синхронно в первом `draw_card`; `start_card_animation`/`card_positions`
  каждый кадр создают `Vec`/`HashMap<PathBuf,f32>` и клонируют пути;
  `visible_carousel()` обходит все N и сортирует 4 раза за кадр + на
  каждое движение мыши (O(N) hit). Новая текущая карточка телепортируется
  в центр (from=to), анимируются только боковые. `CardKey` без размеров:
  после resize старые карточки блитятся в новый rect без масштаба.
- Пропуск финального кадра анимации: `animating()` проверяется после
  рендера по новому `Instant`; hover во время анимации пересобирает карточку.
- `blit_card`/`copy_opaque`/`blend_opaque` при разных размерах ведут себя
  по-разному (copy рисует 1:1 в левый верхний угол, blend выходит); после
  resize старый фон без масштаба.
- 4K: буферы по 33,2 МБ (Pixmap+фон+fade+2 SHM), пул 33–66 МБ, сетка 30
  плиток, фон 424×238 растягивается ×9, UI остаётся мелким (капсула 841,
  5 колонок); `scale_factor_changed` пуст.
- **Фикс:** переиспользуемый Pixmap/буфер, два SHM-слота, dirty-rect и
  `damage_buffer` по областям (как минимум бар 841×46 при hover), SIMD/u32
  fade и swizzle, `blit_card` строками/memcpy для alpha=255, кэш масштаба
  и фона, кэш маски/плиток, кэш глифов/строк/элизии, убрать `hovered` из
  CardKey и `PathBuf`-ключи (числовые id/плоские массивы), прогрев всех
  видимых delta, кэш/таймер для `frame_pending`, отказ от пустого commit,
  честный `--bench` (фазы, p50/p95, SHM, fade, анимации, VmHWM).

### UI, ввод, сетка, поиск
- Капсула `bar_w=841` фикс: на 720×1280 `bar_x=-60.5`, Close (738.5..768.5)
  полностью за экраном, label обрезан; на 800×600 Close 778.5..808.5
  обрезан на 8,5 px. Нужна адаптивная ширина/сжатие search/theme/label/
  точек. При H<326 `container_y<0`.
- Точки 18×18 (шаг 23, зазор хита 5 px), кнопки 30/34 — меньше 24/36;
  выбранная точка только радиусом 8.85 vs 7.5 (без кольца/галки/анимации).
  `All` и `Gray` — две серые точки; `All` почти невидима в light.
  Label при hover показывает hovered-цвет, хотя выбран другой; клик по
  label сбрасывает фильтр в All; в Rust у label нет подложки (в QML была).
  Чип темы показывает состояние, а не действие; `theme_busy` не виден
  (клики молча игнорируются). Refresh ⟳, Random ⇄, Close ✕, Esc, клик вне
  — дубли и слабая семантика. Глифы ⟳⇄✕★ в DejaVu есть, но нет fallback
  для emoji/CJK/редких символов.
- `on_click` на Press (см. P0-6); после клика hover не пересчитывается
  (`Hover::Card/Tile/Retry` остаётся от старого состояния), `update_cursor`
  после close шлёт `set_shape` со старым serial; `close/closed/Leave` не
  сбрасывают `pointer_serial`/hover/shift; Enter не пересчитывает hover;
  `set_shape` шлётся на каждый motion.
- `Focus::Search` остаётся после кликов по Label/Dot/Theme/Refresh/Random/
  Retry → `r/g///` и стрелки уходят в запрос. `Down` снимает фокус,
  остальные — нет.
- Клавиатура: `r`, `g`, `/` проверяют только `utf8` → на RU не работают
  (физические R/G/Slash дают `к/п/.`), `h/l/j/k` + Р/Д/О/Л работают. В
  сетке буквы не работают; нет Home/End/PgUp/PgDn; Left/Right не переходят
  на соседнюю строку; `move_grid` на неполной строке прыгает на 2 колонки
  левее (18 обоев: Down из index 13/14 → 17); Shift+стрелки в сетке
  меняют цвет. Repeat `/` печатает `///`, repeat `g` мигает, repeat `r`/
  `Esc`/Enter повторяют действие; Shift залипает после leave.
- Поиск: нет Ctrl+V/A/C/X/U/W, Ctrl+Backspace/Delete, Ctrl+стрелок,
  выделения мышью/Shift, IME; клик всегда ставит каретку в конец; длинный
  запрос (>~20 симв.) обрезается без горизонтальной прокрутки, каретка
  исчезает; магические константы базовой линии.
- Колесо/тачпад: `wheel_accum` не сбрасывается при cooldown (лишний шаг
  после паузы); вертикальное колесо в карусели крутит **назад**
  относительно QML/сетки (`direction=-1` → `step(-1)`); в сетке
  горизонтальный скролл инвертирован; колесо скроллит даже над капсулой/
  поиском; после скролла hover=None, но курсор не обновляется; выбор оси
  по `value120 != 0` вместо `AxisSource`; `relative_direction`/`stop`
  игнорируются.
- Сетка/состояние: `scroll_grid` меняет только `scroll_row`, выбранная
  плитка уезжает за экран, Enter применяет невидимую; `rebuild` всегда
  `scroll_row=0` и `ensure_grid_visible` не вызывается после open/reload/
  query/filter/ThumbsReady → выбранная плитка за экраном; выбор теряется
  при пустом фильтре (`selected_path()` None → после очистки прыжок к
  current/0); нет debounce (QML 120/60 мс); stale hover после rebuild.
  Сетка смещена влево на ~31 px; `rows_visible` на 800×600 занижен.
- Empty state: Retry при активном фильтре/поиске ничего не сбрасывает
  (нужен «Сбросить фильтр» + «Пересканировать»); `scan` ошибки глотает;
  нет спиннера/loading; спиннер/индикация загрузки потеряны из QML.
- **Фикс:** адаптивная капсула (все rect в экране, хит ≥24/36), кольцо/
  галка selected, подложки/hover из темы, иконки/тултипы; выбрать на
  Release, применяет Enter/кнопка; клик вне поиска → Focus::List;
  пересчитывать hover по `last_pointer` после любого изменения состояния
  и обновлять курсор только при смене формы; раскладко-независимые
  шорткаты (`raw_code`/keysym), Home/End/PgUp/PgDn, корректный `move_grid`
  и `ensure_grid_visible`; сохранять выбор через пустой фильтр; debounce
  поиска; скролл-бар/видимость selected; колесо только над контентом,
  правильные знаки, сброс accum, AxisSource; применить `prewarm`/dirty
  regions; `?`-оверлей и строка подсказок; клик в зазоры/поля — no-op.

### Тема, Noctalia, цвета
- См. P0-7/P0-8. Дополнительно: `settings.toml` — runtime-истина (mode,
  source, wallpaper directory/last), `config.toml` — HM-дефолт (может
  расходиться); `theme-health.py` сравнивает config.toml с IPC и ругается
  ложно, подсказка «обе ветки на .default» устарела, контраст проверяется
  только для 3 пар. `.backup` шаблона рядом с живым — на `.default`.
  `XDG_CONFIG_HOME`/`XDG_STATE_HOME` в `config.rs` игнорируются; `HOME`
  fallback `/home/Michael`; `noctalia`/`fc-match` ищутся по PATH.
- **Контракт:** обе ветки палитры пишутся за один проход и не зависят от
  активного mode; `theme-mode-set` не переписывает файл при неизменном
  результате; `templates-apply` дублирует авто-регенерацию. Успех toggle
  проверять по `settings.toml`; `current.json` — отдельное событие
  «палитра перегенерирована» (watcher). Деградация (нет ветки/битый hex/
  dark==light/fallback) должна быть видна в `status`/логе, не ломать UI.

### Обои (детали)
- См. P0-9. Дополнительно: `scan()` не отличает «пусто» от «нет прав/
  каталога», скрытые/`._` попадают, не-UTF8 имя пустое, сортировка с двумя
  `to_lowercase()` на сравнение и без tie-break; симлинки follow, подпапки
  нет (политику зафиксировать). `spawn_thumbs` без флага «идёт», результат
  `bool` игнорируется, `ThumbsReady` шлётся всегда. `load_thumb`
  классифицирует даже если pixmap уже в кэше (но пропускает из-за
  contains_key). `Msg::ThumbsReady` без ключей/ошибок/поколения — main
  не знает, что готово. `render_cli` `ensure_thumb` синхронно для всех,
  ошибки игнорируются, `--width/--height` не влияют на `load_full`.
- Тесты: ключ кэша (`"a b.jpg"`≠`"a_b.jpg"`, кириллица, не-UTF8, size при
  той же секунде, nanos, версия), cover-кроп портрет/квадрат/21:9/16:9,
  alpha-PNG → `#101014`, EXIF orientation 2–8, JPEG с обманным
  расширением, 1×1000/100000×100 без OOM, лимиты 20000×20000,
  битый существующий кэш перегенерируется, параллельные ensure не портят,
  q86; классификатор на 95% синего + 5% красного → Blue, серый/белый/
  чёрный → Gray, коричневый → Orange, navy, magenta; reload сохраняет
  категории; `load_full` target size/16:10/21:9; `apply` валидация;
  `apply_random` исключает current; `--bench` без `--out`.

### Краевые случаи и безопасность
- Данные: нет каталога/прав/удалён во время работы; 0 после фильтра;
  битые/неверное расширение/BMP; 10 000 файлов → OOM (~4 ГБ thumbs);
  имена с пробелами/кавычками/`\n`/NUL/`..`/ведущим `-`/RTL/эмодзи/
  не-UTF8. `std::env::args()` паникует на не-UTF8; IPC только UTF-8;
  `args.join(" ")` склеивает аргументы; Noctalia без `--`.
- Окружение: `noctalia`/`fc-match` отсутствуют/зависли; нет/битый
  `current.json`/`settings.toml`; нет `wl_compositor`/`wlr_layer_shell`/
  `wl_shm` (expect-паника); `wl_shm` без `Abgr8888/Argb8888` (Argb не
  проверяется в formats); `wp_cursor_shape_v1` отсутствует (нет
  fallback); `XDG_RUNTIME_DIR` пустой/относительный → cwd/`/tmp`; нет
  `HOME` → `/home/Michael`; fallback-шрифты в `text.rs` не существуют,
  при сбое `fc-match` весь текст исчезает без ошибки; `fc-match`/`noctalia`
  через PATH.
- Время/состояние: часы/`mtime > old` при NTP; `Instant` и sleep/resume
  (frame_pending); random `subsec_nanos() % len`; SIGTERM/SIGINT не
  убирают сокет; `closed()`/`close()` рассинхрон; stale hover/cursor;
  theme_busy через close/open.
- **Фикс:** типизированные `Result` + сообщения в `status`/лог; panic
  hook; лимиты (query 256, surface 320..8192, IPC 4–8 КБ, image limits,
  max concurrent decodes 1–2, thumbs LRU, max files/pagination); проверки
  `is_file`/canonicalize/каталог для apply; `--`; `args_os`; валидировать
  оба shm-формата; graceful shutdown; safety-комментарии к `unsafe
  malloc_trim` (и `#[cfg(target_env = "gnu")]`); системный unit.

### Сборка, тесты, документация
- См. P0-12. `Cargo.toml`: edition 2024, `rust-version 1.86`, зависимости
  все используются, `image 0.25.9` (lock), нет `dev-dependencies`, нет
  `#[test]`/`tests/`/CI. `flake.lock` от 11.11.2026. Версии: crate 0.1.0
  vs flake 1.0.0. Git: `main`, remote нет, HEAD `a772fba` (22.11),
  незакоммичены `theme/ui/wayland`, `CRITIQUE.md` untracked; секретов нет.
- Первые 12 тестов: `elide_middle` (узкие ширины/таймаут), `Color::hex`
  (не-ASCII), `frame`/`bar_hover` на 8 разрешениях, `hit` сетки (под
  сеткой/зазоры), `visible_carousel` (N=0..10), `blend_pixel` (одна
  альфа), `themes_differ`/`PartialEq` (mode), `ipc::parse`, `thumb_path`
  коллизии, `ensure_thumb`/`load_thumb` (не-16:9/alpha/BMP/EXIF/битый),
  `classify`, CLI `render` (width 0, --out --grid, --bench без --out).
  Далее: golden PNG (carousel/grid/empty/light/dark/toast/long-query),
  золотые пиксельные пробы, IPC-тесты (0600, peercred, timeout, лимит
  строки, второй инстанс), фейковые `noctalia`/`fc-match`, тесты темы
  (skip-if-unchanged, внешние изменения, fallback), RSS-регресс
  (скрытый/открытый/после close/VmHWM), `cargo fmt --check`/`clippy -D
  warnings` в CI.
- `--bench`: измеряет только тёплый `Renderer::render` без SHM, fade,
  анимаций, prewarm, декодов и `noctalia` (и требует `--out`). Нужны
  фазы: render carousel cold/warm, grid, empty, bar-hover, encode
  shm-abgr/argb, frame full, fade, anim/step, cards cold/prewarm,
  decode/ensure/classify; p50/p95/p99/max + VmHWM; флаги `--dir`/`--shm-format`.

---

## 3. План к идеалу

### P0 — сначала (доверие, стабильность, мгновенность)
- [ ] Все внешние команды и декоды вынести из event loop/рендера; читать
      `current.json`/`settings.toml` файлами; `draw_empty` без subprocess;
      таймауты/kill для `noctalia`/`fc-match`.
- [ ] Ввести `PaletteSnapshot` (13 ролей, обе ветки, mode из settings,
      fingerprint), `fallback(mode)`, точный `PartialEq`; optimistic toggle
      на точную ветку target; одна фоновая `theme-mode-set` с таймаутом;
      watcher файлов на calloop (только visible), без 50× polling;
      убрать `theme_cache`/`remember_theme`/`instant_mode`/`palette_surface`.
- [ ] `apply`: валидация пути; фоновая `wallpaper-set` с таймаутом;
      `apply_busy`, результат через Msg; не закрывать окно/не врать до
      успеха; после успеха — перечитать/подхватить палитру watcher'ом.
- [ ] Фон: не обнулять до готовности нового; первый кадр из кэша/превью
      без solid flash; `FullImage` пересобирает фон из full; ключ +
      generation; fade old→new; `ThumbsReady`/reload не трогают фон.
- [ ] Hit-test: сетка внутри `grid.rect`/клип по bottom/зазоры no-op;
      `checked_sub`; карусель по анимированным позициям или блокировка
      кликов; не закрывать по кликам мимо внутри контентной зоны.
- [ ] Клики: выбор на Release (press фиксирует цель); одиночный клик =
      выбор в обеих модах; применять по Enter и кнопке `Применить`;
      убрать click-through; `★` → `Now/✓` в карусели и сетке; рамка
      selected; `r`/random = выбор случайной.
- [ ] Тема/UI: 13 ролей, убрать все белые alpha/хардкоды, контрастные
      точки (кольцо/галка), Retry с рамкой, toast из error, scrim по
      режиму, `blend_pixel` одинарная альфа.
- [ ] Обои: фикс Gray после reload (категории отдельно/переносить),
      ключ кэша (FNV/хэш имени+size+mtime_ns+version), атомарная запись
      q86, cover-кроп + alpha + EXIF + guessed format + Limits, `bmp`
      feature, скрытые/`._`/lossy имена/Result скана, OKLab-классификатор
      с sidecar `.cat`, `load_full(path,w,h)` с preflight/limits и без
      Rgba32F-гиганта, latest-wins, negative-cache.
- [ ] Паники/зависания: `elide_middle` (ранний выход+лимит), `Color::hex`
      ASCII, убрать `expect` на runtime-размерах, `draw() -> Result` и
      frame только после commit, frame_pending-таймер, проверка surface
      в callbacks, единый `teardown_window()` для close/closed/quit,
      panic hook + лог, `overflow-checks=true`.
- [ ] IPC/запуск: lock/flock, bind после init, XDG_RUNTIME_DIR только
      абсолютный, сокет 0600, SO_PEERCRED, per-connection thread/limit +
      timeouts + лимит строки, `apply` канонизация/каталог, клиентские
      таймауты и ошибка на пустой ответ, graceful quit, stderr в лог.
- [ ] Воркеры/память: bounded pool, JobId/epoch/cancel, LRU thumbs/bg/
      images, не грузить все превью скрытым, `MALLOC_ARENA_MAX=2`/allocator,
      убрать redundant `to_vec`/`feather_edges` на hover, переиспользовать
      Pixmap/маску, dirty-rect/bar cache, убрать `hovered` из CardKey.
- [ ] Nix/запуск: `buildRustPackage` в flake (src ./rs, Cargo.lock,
      --locked), `packages.default` = Rust, HM-установка, systemd unit
      (graphical-session, After/Wants noctalia, Restart=on-failure,
      PATH/fontconfig, MALLOC_ARENA_MAX), `profile.lua` → команда,
      убрать daemon из autostart, `run.sh` без сборки и с `"$@"`.
- [ ] Тесты на всё выше + CI (fmt/clippy/test); переписать README/
      RUST_HANDOFF (удалить ложные утверждения), USAGE, закоммитить.

### P1 — UX и скорость после P0
- [ ] Адаптивная капсула (ширина/сжатие, 800×600/720×1280, все rect в
      экране), хит-зоны точек ≥24/кнопок ≥36, выбранная точка с кольцом/
      галкой/анимацией, подписи/тултипы, счётчики/сброс фильтра, Clear
      поиска, `themeBusy`-индикация, спиннер/loading.
- [ ] Клавиатура: раскладко-независимые `r/g///?` (raw_code/keysym),
      буквы в сетке, Home/End/PgUp/PgDn, переходы строк с неполной
      строкой, Shift+стрелки как в QML, игнор repeat для одноразовых,
      сброс Shift на leave/open/close.
- [ ] Поиск: выделение/буфер/Ctrl-шорткаты/словные удаления, клик по
      позиции, горизонтальный скролл/видимая каретка, debounce 100–120 мс,
      лимит длины, сохранение выбора при пустом результате, ensure
      visible после rebuild/reload/фильтра.
- [ ] Колесо: не над капсулой, правильные знаки карусели/сетки,
      сброс accum при cooldown/AxisStop, доминирующая ось жеста,
      AxisSource, обновление hover/курсора, selection не за экраном.
- [ ] Производительность: кэш глифов/строк/элизии, кэш маски/плиток,
      SIMD fade/swizzle, blit_card по строкам, кэш бара/слоёв + damage
      regions, числовые id вместо PathBuf, O(9) visible/hit, prewarm
      соседей, финальный кадр анимации, configure без лишнего draw.
- [ ] HiDPI/4K: scale_factor_changed + buffer_scale/fractional-scale,
      адаптивная сетка/капсула от размера/DPI, пул под размер, инвалидация
      карточек/фона/маски при resize, фон из full/экрана.
- [ ] Watcher папки (inotify/calloop timer с debounce), negative-cache
      ошибок скана/декода, ошибки в UI, Retry = сброс фильтра/Rescan.
- [ ] `render_cli` использует тот же пайплайн/фон, валидный парсер CLI,
      честный bench; мёртвый код и форматирование.

### P2 — надёжность/наблюдаемость/расширения
- [ ] Структурный `status` (JSON/ключ=значение: theme/degraded/source,
      items/errors/font_ok/jobs), ответы команд с ошибками; логи с
      уровнями; `Trim` реально чистит кэши/trim.
- [ ] Golden PNG + perf-тесты, RSS-регресс, CI; fuzz парсеров/elide/IPC.
- [ ] Git remote/бэкап, `flake.lock` update, версии 0.1.0/1.0.0, QML —
      legacy (архив/отдельный пакет), обновить `theme-health.py`
      (settings vs config, 13 ролей, пары контраста, подсказки).
- [ ] Избранное/сортировка/теги/счётчик/«К текущим»/просмотрщик; мульти-
      монитор и расписание — только по запросу.

### Что не трогать
- Софтверный tiny-skia, событийный рендер по frame callbacks, 0% CPU в
  простое; бюджет памяти как цель (не тащить GPU/композитор).
- Геометрию coverflow (900×420 / 135×420 / скос 30 / зазор 6 / 110 мс
  OutCubic) и сетку 5×16:9 с именем на градиенте — менять только
  адаптивно, не ломая узнаваемость.
- Клавиши hjkl/Р-Д-О-Л, стрелки, Enter, Esc, `/`, курсоры
  `wp_cursor_shape_v1`, drag-free скролл.
- Демон + Unix-socket IPC (`toggle/open/close/apply/theme-toggle/trim/
  status/quit`) и offscreen `render --out` — расширять тестами.
- DejaVu Sans как базовый шрифт; Noctalia-шаблон `picker-palette.json`
  с `.dark/.light` — источник истины для палитры.

---

## Приложение. Новые обои (20.12.2026)

Удалены 32 старых файла (21 градиент + 11 Modern Geometric).
Бэкап: `~/.local/state/opencode/archive/wallpapers-old-20261220.tar.gz`
(4,4 МБ). В `~/Data/Pictures/Wallpapers` — 18 2D-casual иллюстраций с
wallhaven: 9 PNG, 9 JPEG; 1920×1080…5120×2880; все ~16:9; разные палитры.
В кэше `thumbs-rs` 18 JPEG 424×238 (`<name>-<mtime_sec>.jpg` — новый ключ
сменится при фиксе P0-9).

| Файл | Разрешение | Favs | Источник |
|---|---|---|---|
| `01-coral-sun.png` | 3840×2160 | 1356 | https://wallhaven.cc/w/e7kpl8 |
| `02-pastel-lake.png` | 2560×1440 | 46 | https://wallhaven.cc/w/gpx73q |
| `03-crimson-tree.jpg` | 1920×1080 | 211 | https://wallhaven.cc/w/nzwjvg |
| `04-meadow-pixel.png` | 3640×2048 | 478 | https://wallhaven.cc/w/213edy |
| `05-island-clouds.png` | 3840×2160 | 376 | https://wallhaven.cc/w/x621xo |
| `06-cozy-window.jpg` | 1920×1080 | 495 | https://wallhaven.cc/w/g85vp3 |
| `07-sunny-fields.jpg` | 5120×2880 | 198 | https://wallhaven.cc/w/lm3ek2 |
| `08-pink-lake-pixel.png` | 1920×1080 | 145 | https://wallhaven.cc/w/96mp5x |
| `09-purple-peaks.jpg` | 3840×2160 | 196 | https://wallhaven.cc/w/p8zvr9 |
| `10-dusk-station.png` | 3840×2160 | 557 | https://wallhaven.cc/w/3q9qky |
| `11-patchwork-valley.png` | 3840×2160 | 603 | https://wallhaven.cc/w/7j3lve |
| `12-teal-aurora.jpg` | 3840×2160 | 152 | https://wallhaven.cc/w/xlxlw3 |
| `13-lavender-planet.jpg` | 3840×2160 | 418 | https://wallhaven.cc/w/oxeo25 |
| `14-turquoise-island.jpg` | 3840×2160 | 553 | https://wallhaven.cc/w/3lrw69 |
| `15-red-biplane.png` | 2560×1440 | 272 | https://wallhaven.cc/w/dpv9mj |
| `16-dusk-city.jpg` | 1920×1080 | 257 | https://wallhaven.cc/w/q6d5lr |
| `17-hill-house.jpg` | 3840×2160 | 370 | https://wallhaven.cc/w/l8r85q |
| `18-pixel-sunset.png` | 1920×1080 | 85 | https://wallhaven.cc/w/r2rek7 |

Текущая на 20:42 — `09-purple-peaks.jpg`, тема `dark`; Noctalia
перегенерировала палитру (dark `mPrimary #6ce8ef / #0f1415`, light
`#00696e / #f5fafa`). Превью пересобраны, демон перечитан (`items=18`).
