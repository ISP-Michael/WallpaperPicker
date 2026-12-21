# wallpaper-picker (Rust)

Нативный пикер обоев для Hyprland + Noctalia (layer-shell + tiny-skia).
QML/Quickshell в корне репозитория — legacy fallback, основной рантайм — этот крейт.

## Сборка и запуск

```bash
cd ~/Data/Projects/WallpaperPicker/rs
nix develop .. --command cargo build --release   # release
nix develop .. --command cargo test              # unit-тесты
./run.sh toggle|open|close|reload|ping|status|trim|theme-toggle|quit
./run.sh apply /abs/path/to/wallpaper.jpg
```

`run.sh` только запускает готовый бинарь (release, иначе debug) и передаёт все
аргументы. Автосборки из скрипта больше нет. На хосте пакет собирается из
`flake.nix` (`nix build .#default`, `buildRustPackage --locked` с тестами) и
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
  увеличенные хит-зоны (36 px / ≥24 px), при наведении — тултипы. В поиске
  есть кнопка очистки `✕`; пока грузятся превью, в подсказке крутится спиннер.
- Coverflow: текущая 900×420 (из полноразмерного кадра), боковые 135×420
  (из превью), скос 30, анимация 110 мс. Сетка: 5 колонок, кэш плиток.
- Текущие обои отмечены пилюлей `Now` в карусели и сетке.
- Светлая/тёмная тема: цвета из `~/.config/noctalia/palettes/current.json`
  (13 ролей), режим — из `~/.local/state/noctalia/settings.toml` (`[theme] mode`),
  fallback — `config.toml`. Переключение: сразу точная ветка target из
  `current.json`, в фоне одна команда `noctalia msg theme-mode-set <mode>`
  (таймаут 3 с), watcher файлов подхватывает внешние изменения/перегенерацию
  палитры (без 50× polling). `theme_busy` отображается приглушением чипа.
- Применение обоев: Enter (в поиске тоже), проверка пути (канонический файл в
  каталоге обоев), фоновая `noctalia msg wallpaper-set` с таймаутом 3 с;
  ошибка — toast на поверхности, окно остаётся открытым.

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
| `Esc` | в поиске: снять выделение/очистить, затем выйти; в списке: закрыть |
| `←/→`, `Home`/`End`, `Shift+стрелки` | поиск: каретка и выделение; клик в поле ставит каретку по позиции |
| `Ctrl+A/C/X/V/U`, `Ctrl+Backspace/Delete`, `Ctrl+←/→` | поиск: выделить всё, буфер, очистить, удалить слово/перейти по словам (лимит 256 символов) |
| `Backspace`/`Delete` | поиск: удалить символ/выделение |
| колесо/тачпад | карусель: вниз = следующая, вверх = предыдущая; сетка: прокрутка (выделение остаётся видимым). Над капсулой колесо игнорируется. Тачпад: 40 px / 80 мс, колесо: 120 / 90 мс |
| клик вне контента | закрыть; клик в зазор/поле сетки или в полосу карусели — no-op |

Повтор клавиш: навигация/редактирование повторяются, одноразовые команды
(`r`, `g`, `/`, `Esc`, `Enter`) игнорируют repeat.

## Проверка без вывода окна

```bash
./target/release/wallpaper-picker render --out /tmp/wp.png [--width 1920 --height 1080]
./target/release/wallpaper-picker render --grid --out /tmp/wp-grid.png
./target/release/wallpaper-picker render --filter red --out /tmp/wp-red.png
./target/release/wallpaper-picker render --query blue --out /tmp/wp-blue.png
./target/release/wallpaper-picker render --select 8 --out /tmp/wp-8.png
./target/release/wallpaper-picker render --bench 100 [--grid]   # без --out
```

`--bench` печатает min/median/p95/max/avg для тёплого `Renderer::render`
(без SHM-копирования, fade и декодов). CLI использует тот же пайплайн:
`render` читает палитру/настройки из файлов, не запускает `noctalia`.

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
- `status` — строка `key=value`: `size`, `visible`, `view`, `items`, `filtered`,
  `selected`, `current`, `theme`, `busy`, `loading`, `jobs`, `images`,
  `font_ok`, `format`, `cursor`, `palette_degraded`, `palette_errors`,
  `scan_error`.

## Тесты

`nix develop .. --command cargo test` — 22 unit-теста: `Color::hex` (ASCII),
hue-границы, `elide_middle` (включая узкие ширины), `ipc::parse` (пробелы,
кавычки), геометрия капсулы на 4 разрешениях, hit-test сетки (под сеткой,
зазоры, underflow), `rows_visible`, сохранение выбора через пустой фильтр,
`move_grid` на неполной строке, `visible_carousel` без дублей, классификатор
(доминирующий цвет/акцент/серый), cover-кроп, клик/очистка поиска, `grid_page`,
сброс выделения при правке запроса, увеличенные хит-зоны/тултипы, границы слов.

## Ограничения (актуально)

- Нет кнопки «Применить» в капсуле: применяет Enter (подсказка внизу экрана).
- Поиск: есть клавиатурное выделение, буфер, Ctrl-шорткаты, словные удаления и
  клик по позиции; нет выделения мышью/drag и IME. Фильтрация без debounce
  (на 18 обоях пересборка мгновенная).
- Нет hover-анимаций, скелетонов, мультимонитора и HiDPI/fractional-scale:
  `scale_factor_changed` пока no-op, рендер идёт в логическом размере (на
  текущем экране 1920×1080 scale 1). Нет кропа/расписания/избранного/сортировки.
- `--bench` не включает SHM-копирование/commit/fade/декоды (см. выше).
- QML-версия в корне — legacy fallback (`../run.sh`), не основной рантайм.
- Сводный аудит и оставшиеся P1/P2 задачи — в `../CRITIQUE.md`.
