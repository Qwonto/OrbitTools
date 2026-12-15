# Orbit / Print Grid

**Бумага в клетку или в точку с независимой калибровкой X и Y.** Генератор SVG для эскизов, выкроек и планов. Работает локально, не требует учётной записи, не отправляет лист на принтер.

[Открыть готовый лист А4](examples/a4.svg) · [Лист в точку](examples/dots.svg) · [English](#english)

<img src="examples/a4.svg" alt="Результат утилиты: лист A4, шаг 5 мм, горизонтальная и вертикальная контрольные линейки по 100 мм" width="415">

## Как печатать

1. Создайте контрольный лист. В PowerShell перейдите в каталог с программой и выполните:

   ```powershell
   .\print-grid.exe --grid 5 --label "Размеры и раскрой" --output test.svg
   ```

2. Откройте SVG в программе, которая сохраняет точный размер страницы, например Inkscape. Выберите бумагу A4 и **масштаб 100%**, без подгонки. Измерьте расстояния между центрами крайних рисок каждой из двух линеек длиной 100 мм.
3. Если по горизонтали получилось 99,2 мм, а по вертикали 100,4 мм, создайте новый лист:

   ```powershell
   .\print-grid.exe --grid 5 --measured-x 99,2 --measured-y 100,4 --output corrected.svg
   ```

4. Печатайте с теми же настройками. Перепроверьте обе линейки. Если результат неудовлетворителен, проверьте масштаб и формат страницы. Не подставляйте измерения исправленного листа как исходные.

Для точечной сетки или карманного плана:

```powershell
.\print-grid.exe --landscape --dots --ink plum --label "Design notes" --output dots.svg
.\print-grid.exe --paper letter --grid 2.54 --major 10 --ink graphite --output inch.svg
.\print-grid.exe --help-ru
```

## English

Generate line or dot paper with two 100 mm test rulers. Print an *uncorrected* sheet at actual size, measure both rulers from tick center to tick center, then enter those original readings via `--measured-x` and `--measured-y`. Print the second sheet with the same settings and verify. The tool scales the X and Y grid pitches independently by `100 / reading`; it never scales the paper. It does not calibrate a printer driver.

| Option | Default | Accepted values |
|---|---:|---|
| `--paper` | `a4` | `a3`, `a4`, `letter`, `legal`; add `--landscape` to rotate |
| `--grid` | 5 | 1–50 mm; up to two decimals, comma or period |
| `--major` | 5 | Every 2–20 cells |
| `--margin` | 12 | 6–25 mm; allow more for printer limits |
| `--measured-x`, `--measured-y` | 100 | 90–110 mm per axis |
| `--label` | Graph paper / Dot grid | 1–20 characters, escaped as text |
| `--ink` | `blue` | `blue`, `plum`, `graphite`; add `--dots` for dot paper |
| `--output` | stdout | A **new** .svg file. Existing files are never replaced. |

The cell count excludes incomplete cells. The outer border and major intervals are emphasized. With no arguments on a terminal the app shows help; when piped, it emits a default A4 SVG. Prefer `--output` on Windows so shell redirection cannot change the UTF-8 encoding. Exit status 0: success, 2: invalid options or I/O error. An interrupted write can leave a partial new file.

**Limits:** Two constant scale factors do not correct rotation, skew, variable feed drift, media shrinkage or clipping. Output measurements depend on the viewer, driver and printer. Not intended for precision metrology.

## Build and verification

Rust 1.75+ (edition 2021), no external crates. Run inside this folder:

```sh
cargo test --locked --offline
cargo build --release --locked --offline
```

The example SVGs are direct CLI output, not mockups. Linux tests exercise the command line, page geometry, calibration, escaping, output creation and overwrite refusal. The Windows x64 build was cross-compiled; native Windows launch and physical printing have not been verified.
