# wallpaper-picker (Rust)

Нативный пикер обоев для Hyprland + Noctalia. Заменяет QML-версию из корня репозитория;
QML остаётся запасным вариантом, пока Rust не дошёл до parity.

## Сборка

```bash
cd ~/Data/Projects/WallpaperPicker/rs
nix develop .. --command cargo build --release
```

Dev-shell объявлен в `../flake.nix` (rustc, cargo, clippy, rustfmt, libxkbcommon,
pkg-config). Отдельно ставить Rust в систему не нужно.

## Запуск

```bash
./run.sh toggle     # открыть/закрыть
./run.sh open
./run.sh close
./run.sh ping
./run.sh status    # размер surface, видимость, число обоев, текущая, тема
./run.sh quit      # остановить демон
```

`run.sh` сам собирает debug-бинарь, если его нет, и запускает демон при первом
вызове. Демон скрыт до `open`/`toggle`: layer-shell surface создан без буфера,
фокус не забирает.

Ручной запуск в форграунде (для логов):

```bash
./target/release/wallpaper-picker daemon
```

## Проверка без вывода окна

```bash
./target/release/wallpaper-picker render --out /tmp/wp.png
```

Рендерит кадр 1920×1080 в PNG: палитра Noctalia, сетка обоев, выбранная обоя,
подписи. Удобно проверять вёрстку и шрифты, не трогая экран.

## Управление

| Ввод | Действие |
|---|---|
| `Esc` | очистить поиск, второй раз — закрыть |
| `Enter` | применить выбранную обоину |
| стрелки | перемещение по сетке |
| `Home` / `End` | первая / последняя |
| печать | поиск по имени файла |
| `Backspace` | удалить символ |
| клик по карточке | выбрать; повторный клик — применить |
| клик вне панели | закрыть |
| колесо/тачпад | шаг по сетке (порог 60 px, кулдаун 140 мс) |
| кнопка справа от поиска | переключить dark/light через Noctalia |

## Устройство

- `config.rs` — пути, `noctalia msg` (каталог обоев, текущая обоя, тема).
- `theme.rs` — палитра `~/.config/noctalia/palettes/current.json`.
- `wallpapers.rs` — скан каталога, превью 424×238, кэш
  `~/.cache/wallpaper-picker/thumbs-rs`.
- `text.rs` — `ab_glyph` + DejaVu Sans, кириллица, без Qt.
- `render.rs` — `tiny-skia`, софтверный рендер в RGBA; панель, сетка, поиск,
  кнопка темы.
- `ui.rs` — состояние, фильтр, геометрия сетки, hit-test.
- `wayland.rs` — SCTK layer-shell (`Overlay`, `Exclusive`), клавиатура, указатель,
  SHM-буфер, IPC-сообщения.
- `ipc.rs` — Unix socket `$XDG_RUNTIME_DIR/wallpaper-picker-rs.sock`.

Рендер софтверный намеренно: на Vega 8 VRAM занята панелью/Zen/Telegram, а кадр
перерисовывается только по событию. wgpu оставлен на потом, если понадобятся
анимации с честными 60 fps.

## Ограничения текущего MVP

- Нет coverflow, анимаций, цветовых фильтров и переключателя сетка/карусель.
- Поиск без debounce (21 обоя — не важно).
- `SUPER+W` всё ещё запускает QML-версию; переключение — после проверки Rust.
