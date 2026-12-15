# Orbit Tools

**Маленькие офлайн-утилиты на Rust для конкретных задач.** Не подключаются к сервисам и не отправляют файлы.

![Два реальных примера работы Orbit Tools](docs/preview.png)

У каждой программы свой `.exe`-установщик: ZIP распаковывать не нужно.

| Программа | Что делает | Windows x64 |
|:---|:---|:---|
| [CSV Contract](apps/csv-contract/) | Сравнить CSV с эталоном и найти пустые или повторные ID. | [Setup.exe](https://github.com/Qwonto/OrbitTools/releases/download/v0.1.0/OrbitCsvContract-0.1.0-Setup.exe) |
| [Photo Sequence](apps/photo-sequence/) | Найти пропуски в номерах кадров и потерянные пары RAW/JPEG. | [Setup.exe](https://github.com/Qwonto/OrbitTools/releases/download/v0.1.0/OrbitPhotoSequence-0.1.0-Setup.exe) |
| [Font Pair Check](apps/font-pair-check/) | Проверить, хватит ли глифов основного и резервного шрифтов. | [Setup.exe](https://github.com/Qwonto/OrbitTools/releases/download/v0.1.0/OrbitFontPairCheck-0.1.0-Setup.exe) |
| [Archive Plan](apps/archive-plan/) | Проверить список путей на несовместимость с Windows до распаковки. | [Setup.exe](https://github.com/Qwonto/OrbitTools/releases/download/v0.1.0/OrbitArchivePlan-0.1.0-Setup.exe) |
| [TZ Overlap](apps/tz-overlap/) | Найти общие часы работы команд с заданными UTC-смещениями. | [Setup.exe](https://github.com/Qwonto/OrbitTools/releases/download/v0.1.0/OrbitTzOverlap-0.1.0-Setup.exe) |
| [Receipt Split](apps/receipt-split/) | Разделить чек по весам без потери центов при округлении. | [Setup.exe](https://github.com/Qwonto/OrbitTools/releases/download/v0.1.0/OrbitReceiptSplit-0.1.0-Setup.exe) |
| [Print Grid](apps/print-grid/) | Сделать SVG-сетку с заданным шагом и контрольной шкалой для печати. | [Setup.exe](https://github.com/Qwonto/OrbitTools/releases/download/v0.1.0/OrbitPrintGrid-0.1.0-Setup.exe) |
| [Paste Table](apps/paste-table/) | Превратить табличные данные в безопасную Markdown-таблицу. | [Setup.exe](https://github.com/Qwonto/OrbitTools/releases/download/v0.1.0/OrbitPasteTable-0.1.0-Setup.exe) |
| [Subtitle Shift](apps/subtitle-shift/) | Сдвинуть таймкоды SRT или выровнять по двум точкам. | [Setup.exe](https://github.com/Qwonto/OrbitTools/releases/download/v0.1.0/OrbitSubtitleShift-0.1.0-Setup.exe) |
| [Markdown Assets](apps/markdown-assets/) | Найти битые или неверно записанные пути к картинкам в Markdown. | [Setup.exe](https://github.com/Qwonto/OrbitTools/releases/download/v0.1.0/OrbitMarkdownAssets-0.1.0-Setup.exe) |
| [Chapter Clock](apps/chapter-clock/) | Из списка длительностей или меток сделать главы для видео и проверить таймкоды. | [Setup.exe](https://github.com/Qwonto/OrbitTools/releases/download/v0.1.0/OrbitChapterClock-0.1.0-Setup.exe) |
| [Cut List](apps/cut-list/) | Разложить детали по рейкам с учётом длины и толщины пропила. | [Setup.exe](https://github.com/Qwonto/OrbitTools/releases/download/v0.1.0/OrbitCutList-0.1.0-Setup.exe) |
| [Manifest Diff](apps/manifest-diff/) | Сравнить два списка SHA‑256; не открывает перечисленные файлы. | [Setup.exe](https://github.com/Qwonto/OrbitTools/releases/download/v0.1.0/OrbitManifestDiff-0.1.0-Setup.exe) |

## Использование

Откройте README выбранной программы. В нём есть точный пример, входные данные и ограничения. Это консольные приложения, не графические панели. Если в программе нужны аргументы, открывайте её из терминала.

Каждый проект собирается и тестируется отдельно. Например:

```powershell
cargo test --locked --manifest-path apps/csv-contract/Cargo.toml
cargo run --locked --manifest-path apps/csv-contract/Cargo.toml -- --help
```

## Как выглядят установщики

![Графика отдельных установщиков](docs/setup-art.jpg)

Показана графика мастеров установки, а не снимок Windows.

## Сборка и проверки

Результаты превью получены на Linux с искусственными входными файлами. Windows x64 исполняемые файлы могут быть собраны кросс-компилятором; это не подтверждает запуск установщика на Windows. Эти утилиты не входят автоматически в опубликованный Orbit Installer 1.0.
