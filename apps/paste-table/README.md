# Orbit / Paste Table

**Из Excel или LibreOffice в таблицу GitHub Markdown, локально.** Сохраните данные как UTF-8 TSV или CSV, не загружая их в онлайн-конвертер. Утилита сохраняет ведущие нули и десятичную запятую, выравнивает числа, показывает переносы в ячейках и не превращает текст в HTML.

[Пример TSV](examples/estimate.tsv) · [Результат Markdown](examples/estimate.md) · [English](#english)

| Код | Деталь | Цена | Примечания |
| --- | --- | ---: | --- |
| 001 | Кронштейн | 15,50 | A&#124;B |
| 002 | Шайба | 0,24 | 2 шт&#46; ↵ Матовая |
| 003 | Лист | -3,60 | &lt;остаток&gt; |

## Быстрый старт

Выше показан реальный вывод для [небольшой сметы](examples/estimate.tsv). В PowerShell из папки с программой:

```powershell
.\paste-table.exe estimate.tsv --output estimate.md
.\paste-table.exe --delimiter semicolon data.csv --output report.md
.\paste-table.exe --no-header --lang ru --align l,c,r three-columns.tsv
.\paste-table.exe --help-ru
```

Скопировали ячейки в буфер? В **PowerShell 7** передайте текст напрямую:

```powershell
Get-Clipboard -Raw | .\paste-table.exe --output table.md
```

Программа сама буфер не читает. В старом Windows PowerShell используйте UTF-8 файлы и параметр `--output`, чтобы оболочка не испортила кириллицу. Это не редактор XLSX. Переносы внутри ячейки станут видимыми знаками ↵, табуляция внутри ячейки — ⇥. Если число полей отличается, утилита сообщит номер строки вместо тихой потери данных.

## English

Convert UTF-8 spreadsheet text to one [GitHub Flavored Markdown](https://github.github.com/gfm/) table. No network, clipboard API, spreadsheet runtime or external library. A redirected pipe works on Linux and Windows; supplying input and output filenames avoids shell encoding conversions.

| Flag | Behavior |
|---|---|
| `--delimiter tab` | Default TSV. Alternatives: `comma`, `semicolon`, `pipe`. No guessing. |
| `--literal` | Treat quotes as ordinary text. No quoted multiline cells in this mode. |
| `--no-header` | Keep row 1 as data and insert column names. `--lang ru` names them «Столбец 1» etc.; default `en`. |
| `--align auto` | Right-align columns of simple signed decimals or percentages; leading-zero IDs remain text. |
| `--align l,c,r,a` | Force left, center, right, auto for four columns. Use one setting for all columns or exactly one per column. |
| `--output NEW.md` | Write to a new .md, .markdown or .txt file; never overwrite. `-` or omission writes stdout. |

**Grammar.** UTF-8 with optional BOM; LF, CRLF or CR. An unquoted field cannot contain a quote, delimiter or newline. A quoted field starts at the field boundary with a double quote. Double each embedded quote and close the field immediately before the delimiter, newline or end of file. Quoted newlines and tabs become visible markers. Trailing empty fields count. All rows must have the same number of columns; blank lines are not silently skipped. Use `--literal` for raw tab-separated text containing unescaped quotes.

**Text, not instructions.** Pipes and markup punctuation are encoded as character references so an authored image, tag or Markdown link remains text in GFM. A visible apostrophe marks cells beginning with `=`, `+`, `-` or `@` after whitespace, except simple signed numbers. No formula is executed. Do not treat this display format as a lossless spreadsheet round trip or protection against a different application's import rules, plugins or auto-linking.

**Limits.** 2 MiB of input, 5,000 rows, 80 columns, 100,000 input cells and 64 KiB per decoded field. No XLS/XLSX, embedded NUL or direction override controls. Invalid input is rejected before creating the destination. An I/O failure during a write may leave an incomplete new file. Exit status 0: success, 2: invalid arguments, input or I/O.

## Build and verification

Rust 1.75+ (edition 2021). No external crates. Run inside this folder:

```sh
cargo test --locked --offline
cargo build --release --locked --offline
```

The Linux CLI was tested with UTF-8, embedded quotes, line breaks, hostile markup, malformed and oversized inputs, explicit output and overwrite refusal. GFM rendering was checked with Pandoc. Windows x64 was cross-compiled; native Windows launch was not verified.
