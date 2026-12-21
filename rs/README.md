# wallpaper-picker (Rust)

Нативный пикер обоев для Hyprland + Noctalia (layer-shell + tiny-skia).
QML/Quickshell в корне репозитория — legacy fallback, основной рантайм — этот крейт.

## Сборка и запуск

```bash
cd ~/Data/Projects/WallpaperPicker/rs
nix develop .. --command cargo build --release   # release (версия 1.0.0)
nix develop .. --command cargo test              # 43 теста: unit + golden/perf/fuzz/layered
./run.sh toggle|open|close|reload|ping|status|trim|theme-toggle|quit
./run.sh apply /abs/path/to/wallpaper.jpg
```

`run.sh` только запускает готовый бинарь (release, иначе debug) и передаёт все
аргументы. Автосборки из скрипта больше нет. На хосте пакет собирается из
`flake.nix` (`nix build .#default`, `buildRustPackage --locked` с тестами,
`flake.lock` обновлён на nixpkgs 23bf328 16.12.2026) и
устанавливается в Home Manager; демон живёт в systemd user unit
`wallpaper-picker.service` (`PartOf/After/WantedBy=graphical-session.target`,
`After/Wants=noctalia.service`, `Restart=on-failure`, `RestartSec=2`, PATH с
noctalia/fontconfig, `MALLOC_ARENA_MAX=2`), `profile.lua` вызывает
`wallpaper-picker`. Демон — один экземпляр (flock),
сокет `$XDG_RUNTIME_DIR/wallpaper-picker-rs.sock` с правами 0600, проверка
`SO_PEERCRED` (uid текущего пользователя). При падении/ошибке пишется
`~/.local/state/wallpaper-picker/daemon.log` (XDG_STATE_HOME), panic hook — туда же.

## Интерфейс

- Полноэкранный предпросмотр: фон строится из полноразмерного кадра (размер
  экрана), до его готовности — из кэшированного превью; смена фона — fade 200 мс.
- Капсула 841×46 (адаптивно сжимается на узких экранах 800×600/720×1280):
  цветовой фильтр (подпись + 10 точек), вид, refresh, random, Light/Dark,
  поиск, закрытие. Под капсулой — строка подсказок хоткеев; у кнопок и точек
  увеличенные хит-зоны (36 px / ≥24 px), плавные hover-анимации (120 мс),
  анимация кольца выбранной точки (180 мс), при наведении — тултипы. В поиске
  есть кнопка очистки `✕`; пока грузятся превью, в подсказке крутится спиннер.
  `?` открывает панель подсказок, клик/`Esc` её закрывают; toast-ошибки
  скрываются через 4 с. Интерфейс рисуется с логическим zoom **1.25×**:
  капсула ~1050×58, шрифты и плашки на 25% крупнее, при этом рендер идёт в
  физический буфер (текст/формы не апскейлятся — чёткость сохраняется).
- Coverflow: текущая 900×420 (из полноразмерного кадра), боковые 135×420
  (из превью), скос 30, анимация 110 мс. Сетка: 5 колонок, кэш плиток;
  прокрутка в сетке (колесо/PgUp/PgDn/переход на другую строку) плавная —
  160 мс OutCubic по визуальному offset строк с клипом по `grid.rect`.
- Текущие обои отмечены пилюлей `Now` в карусели и сетке; избранные — звёздочкой `★`.
- Библиотека (`f` — избранное, `s` — сортировка, `t` — теги): хранится в
  `~/.local/state/wallpaper-picker/library.json` (favorites по имени файла, tags
  нормализуются в нижний регистр, до 16 тегов по 24 символа, sort: name /
  name_desc / recent / favorites). Теги и избранное доступны в поиске:
  `#tag` (все теги через AND), `#fav`/`is:fav`; обычный текст ищет по имени.
  Звёздочка рисуется на карточке/плитке, число избранных — в подсказке.
- Светлая/тёмная тема: цвета из `~/.config/noctalia/palettes/current.json`
  (13 ролей), режим — из `~/.local/state/noctalia/settings.toml` (`[theme] mode`),
  fallback — `config.toml`. Переключение: сразу точная ветка target из
  `current.json`, в фоне одна команда `noctalia msg theme-mode-set <mode>`
  (таймаут 3 с), watcher файлов подхватывает внешние изменения/перегенерацию
  палитры (без 50× polling). `theme_busy` отображается приглушением чипа.
- Применение обоев: Enter (в поиске тоже), проверка пути (канонический файл в
  каталоге обоев), фоновая `noctalia msg wallpaper-set` с таймаутом 3 с;
  ошибка — toast на поверхности, окно остаётся открытым.
- Поиск: правки показываются сразу, фильтр пересобирается через debounce 100 мс
  (таймер calloop), выделение мышью/Shift, Ctrl+A/C/X/V/U, словные удаления,
  лимит 256 символов. После rebuild/filter/reload выбранная плитка остаётся
  видимой.
- HiDPI/дробный масштаб: привязаны `wp_fractional_scale_manager_v1` +
  `wp_viewporter` (SCTK reexports protocols); `wp_fractional_scale_v1.preferred_scale`
  задаёт `render_scale = scale120/120` (0.5..4.0), буфер рендерится в
  `round(width*scale) × round(height*scale)`, viewport растягивает его на
  логический размер `width × height` (buffer_scale=1), фон/full-кадры
  декодируются под физический размер, пул/кэши пересоздаются при смене
  масштаба/размера. Если fractional/viewporter недоступны — fallback на
  целочисленный `preferred_buffer_scale`/`scale_factor_changed`.
  Offscreen `--scale 1.5` проверяет дробный путь без Wayland.

## Управление

| Ввод | Действие |
|---|---|
| клик по карточке/плитке | выбрать (подсветка, без применения) |
| `Enter` | применить выбранное |
| `←/→`, `h/l/k/j` (+ русские Р/Д/О/Л) | шаг по карусели / сетке |
| `Shift+←/→` | карусель: предыдущий/следующий цветовой фильтр; сетка: обычное движение |
| `↑/↓` | сетка: вверх/вниз; карусель: не используется |
| `Home`/`End` | сетка: начало/конец строки; карусель: первая/последняя |
| `PgUp`/`PgDn` | сетка: страница по видимым строкам; карусель: ±4 |
| `/` | фокус в поиск (работает и на русской раскладке — по физической клавише) |
| `r` / `⇄` | выбрать случайную обоину в предпросмотре (не применять) |
| `g` | переключить карусель/сетка |
| `?` | панель подсказок (работает на русской раскладке) |
| `f` | добавить/убрать избранное (★) |
| `s` | сортировка: A-Z → Z-A → recent → favorites first |
| `t` | редактор тегов выбранных обоев (Enter — сохранить, Esc — отмена) |
| `#tag` / `#fav` в поиске | фильтр по тегам (AND) / только избранные |
| `Esc` | в поиске: снять выделение/очистить, затем выйти; в списке: закрыть |
| `←/→`, `Home`/`End`, `Shift+стрелки` | поиск: каретка и выделение; клик ставит каретку по позиции, drag мышью выделяет диапазон |
| `Ctrl+A/C/X/V/U`, `Ctrl+Backspace/Delete`, `Ctrl+←/→` | поиск: выделить всё, буфер, очистить, удалить слово/перейти по словам (лимит 256 символов) |
| `Backspace`/`Delete` | поиск: удалить символ/выделение |
| колесо/тачпад | карусель: вниз = следующая, вверх = предыдущая; сетка: прокрутка (выделение остаётся видимым). Над капсулой колесо игнорируется. Тачпад: 40 px / 80 мс, колесо: 120 / 90 мс |
| клик вне контента | закрыть; клик в зазор/поле сетки или в полосу карусели — no-op |

Повтор клавиш: навигация/редактирование повторяются, одноразовые команды
(`r`, `g`, `/`, `?`, `f`, `s`, `t`, `Esc`, `Enter`) игнорируют repeat; физические коды `f/s/t/r/g///h/j/k/l` не зависят от раскладки.

## Проверка без вывода окна

```bash
./target/release/wallpaper-picker render --out /tmp/wp.png [--width 1920 --height 1080]
./target/release/wallpaper-picker render --grid --out /tmp/wp-grid.png
./target/release/wallpaper-picker render --filter red --out /tmp/wp-red.png
./target/release/wallpaper-picker render --query blue --out /tmp/wp-blue.png
./target/release/wallpaper-picker render --select 8 --out /tmp/wp-8.png
./target/release/wallpaper-picker render --scale 1.5 --out /tmp/wp-15.png
./target/release/wallpaper-picker render --bench 100 [--grid]   # без --out
```

`--bench` печатает min/median/p95/max/avg для тёплого `Renderer::render_scaled`
+ ARGB-swizzle (без SHM attach/commit, fade и декодов) и печатает логический/
физический размер и масштаб. CLI использует тот же пайплайн: `render` читает
палитру/настройки из файлов, не запускает `noctalia`.

## Обои и кэш

- Каталог — `[wallpaper] directory` из `~/.local/state/noctalia/settings.toml`
  (fallback `~/.config/noctalia/config.toml`, затем `~/Pictures/Wallpapers`,
  `~/Data/Pictures/Wallpapers`). Скан не рекурсивный, скрытые файлы и `._*`
  пропускаются, не-UTF8 имена показываются через lossy-строку.
- Поддержка: jpg/jpeg/png/webp/bmp (фича `bmp` включена в `image`).
- Превью: 424×238 JPEG q86, cover-кроп (без искажения), альфа сглаживается на
  `#101014`, EXIF orientation применяется, формат определяется по содержимому
  (`with_guessed_format`), лимиты декода (16384 max dim, 40 Мп, 256 МиБ alloc).
- Ключ кэша: FNV-1a64 от пути, размера, mtime (sec+nanos), версии/размеров
  превью — `~/.cache/wallpaper-picker/thumbs-rs/<hash>.jpg`; запись атомарная
  (temp + rename). Рядом `<hash>.cat` — категория классификатора (OKLab/HSV-
  гистограмма взвешенная по площади и хроме, а не один насыщенный блок).
- Полноразмерный кадр: декодируется в фоне один раз на выбранную обоину под
  размер экрана (box-cover resize без `Rgba32F`), используется для карточки и
  фона; ошибки кэшируются (без вечного ретрая), запросы поколений защищают от
  устаревших результатов. Превью грузятся фоновым воркером (инкрементально,
  категории сохраняются между refresh).
- Watcher каталога: поток раз в 400 мс сравнивает `stat` файлов настроек/палитры
  и mtime каталога обоев; новые/удалённые файлы подхватываются после 400 мс
  тишины (debounce на пакетное копирование). Ошибка скана показывается в UI с
  кнопкой Retry/Reset.
- Классификация: 10 фильтров (All/Red/Orange/Yellow/Green/Cyan/Blue/Purple/
  Pink/Gray), порог хроматичности → Gray; после Refresh категории не теряются.
- `status` — строка `key=value`: `size`, `scale`, `render_scale`, `fractional`,
  `visible`, `view`, `items`, `filtered`, `selected`, `current`, `theme`,
  `busy`, `loading`, `jobs`, `images`, `font_ok`, `text_cache`, `thumb_errors`,
  `decode_failed`, `format`, `cursor`, `sort`, `favorites`, `tags`, `damage`,
  `palette_degraded`, `palette_errors`, `scan_error`.
- Лог `~/.local/state/wallpaper-picker/daemon.log` — с уровнями `[INFO]`,
  `[WARN]`, `[ERROR]` и unix-временем.
- Производительность: кэш глифов/ширин/элизии в `TextRenderer`, кэш карточек и
  плиток с числовыми id, O(9) `visible_carousel`/hit, переиспользуемый
  `frame_buf` (без аллокации 8 МБ на кадр), SIMD-swizzle `Argb8888`
  (AVX2/SSE2), векторный u16 fade, `blit_card` копирует непрозрачные серии
  строк, prewarm всех видимых карточек, финальный кадр анимации.
- Слои/damage regions: `content_cache` (фон+контент) + `bar_cache` (полоса
  капсулы с offset-guard) переиспользуются, пока их `ContentKey`/`BarKey`
  совпадают; для hover/поиска/тоста/спиннера перерисовываются только
  повреждённые прямоугольники (bar, hint, tooltip, toast), в SHM копируются
  только они и вызывается `damage_buffer` на каждый; при анимации/модалках/
  смене контента — полный кадр. Отключить слойный путь рантайм-флагом:
  `WP_DAMAGE=0` (или `WALLPAPER_PICKER_DAMAGE=0`) — всегда полный рендер;
  текущий режим виден в `status` как `damage=on/off`. Эквивалентность
  слоёного и полного кадра проверяется unit-тестом (допуск ≤2 по каналу).
- `scripts/ci.sh` — fmt + clippy (`-D warnings`) + тесты (используется в
  `.github/workflows/ci.yml`); `scripts/rss-check.sh` — read-only проверка RSS
  живого systemd-демона (скрыт < 64 МБ — после открытия/закрытия glibc может держать арены; открыт < 180 МБ).

## Тесты

`nix develop .. --command cargo test` — 43 теста: `Color::hex` (ASCII +
fuzz), hue-границы, `elide_middle` (узкие ширины + fuzz), `ipc::parse`
(пробелы/кавычки + fuzz), геометрия капсулы на 4 разрешениях, hit-test сетки
(под сеткой, зазоры, underflow), `rows_visible`, сохранение выбора через
пустой фильтр, `move_grid` на неполной строке, `visible_carousel` без дублей
(включая 8/9), классификатор (доминирующий цвет/акцент/серый), cover-кроп,
клик/очистка поиска, `grid_page`, сброс выделения при правке запроса,
увеличенные хит-зоны/тултипы, границы слов, SIMD-swizzle против scalar,
точность fade, масштабирование canvas 2x, бюджет скорости рендера, бюджет
RSS тестового процесса, golden PNG (карусель/сетка, пропускаются если в
окружении нет DejaVu Sans — например в sandbox Nix build), нормализация тегов/
сортировки/избранного, фильтры `#tag`/`#fav`, layered vs full рендер и
fallback `damage_enabled=false`, тест `ui_canvas_size` (zoom 1.25 + fractional
масштаб дают согласованный физический canvas), easing `GridScrollAnimation`,
clamp `ensure_grid_visible`, hit-test со слоёным visual offset сетки.
Golden обновить: `WP_BLESS_GOLDEN=1 cargo test golden`.

## Ограничения (актуально)

- Нет кнопки «Применить» в капсуле: применяет Enter (подсказка внизу экрана).
- Поиск: есть выделение мышью/drag, клавиатурное выделение, буфер,
  Ctrl-шорткаты, словные удаления и клик по позиции; нет IME/виртуальной
  клавиатуры (SCTK text-input не привязан; DejaVu без CJK fallback; на ноутбуке
  с физической клавиатурой и без тачскрина on-screen клавиатура не нужна).
- Нет скелетонов; мультимонитор — одна overlay-поверхность на активном выходе
  (per-monitor выбор/расписание не делались — только по запросу); расписание
  (автосмена обоев по таймеру) и просмотрщик не делались. Кроп/сортировка/теги/
  избранное — есть; теги редактируются по одной обоина через `t`.
- `--bench` включает render+ARGB swizzle, но не SHM attach/commit/fade/декоды
  (см. выше); софтверный tiny-skia остаётся (0% CPU в простое).
- Git: `origin` — https://github.com/ISP-Michael/WallpaperPicker (публичный);
  локальный бандл-бэкап — `~/Backups/wallpaper-picker-*.bundle`.
- QML-версия в корне — legacy fallback (`../run.sh`), не основной рантайм.
- Сводный аудит и оставшиеся P1/P2 задачи — в `../CRITIQUE.md`.
