# Calculator

The calculator of Nodalix OS (`os.nodalix.Calculator`, "Calculadora"), in Rust on
[Nodalia UI](https://github.com/getnodalia/nodalia-ui) with the
[Nodalia Design Language](https://github.com/getnodalia/nodalia-design). The directory is named
`calculadora/` after the Spanish name, like `ajustes/` and `archivador/`.

## What it does today

- You type the expression the way it is written, on the keyboard or on the keys: `12,5 + 10% × (3 + 4)`,
  `sqrt(2)`, `2π`, `5!`, `sin(30)`. The answer shows under it as you type; Enter (or `=`) makes it
  the new expression and writes it in the history.
- `+ − × ÷ ^ %` and `!`; `*`, `/`, `x`, `·`, `:` are accepted for the same operators.
  `200 + 10%` is 220 (a percentage on the right of a plus or minus is a share of the left), `50%`
  alone is 0.5. A value next to a value multiplies: `2(3+4)`, `2π`.
- Functions: `sqrt` (`√`, `raiz`), `cbrt`, `abs`, `floor`, `ceil`, `round(x; digits)`, `exp`, `ln`,
  `log`, `log2`, `sin`, `cos`, `tan`, `asin`, `acos`, `atan`, `min`, `max`, `pow`. Constants `π`,
  `e`, `tau`, and `ans`, the last answer. Several arguments are separated by `;`, because `,` is a
  decimal mark (`1,5` and `1.5` are the same number; with two marks the last is the decimal one:
  `1,234.5`, `1.234,5`).
- Degrees or radians (menu); the scientific keys are shown from the menu or with Ctrl+S.
- A missing closing parenthesis at the end is forgiven: `(2+3` is 5.
- Results have at most 12 significant digits, so `0.1 + 0.2` is `0.3`, not `0.30000000000000004`;
  very large and very small ones use exponents. `sin(180)` is exactly 0.
- Mistakes are messages, not crashes: division by zero, the root of a negative number, a result
  that does not fit, an expression that is too long (2000 characters) or too deeply nested.
- History (Ctrl+H): the window grows to make room for it; click a line to bring its result back.
  Ctrl+Shift+C copies the result, Escape clears.

- A unit converter (Ctrl+U): length, mass, temperature, area, volume, speed, time and data.

Not done yet: keeping the history between runs, currencies, an icon of its own.

## Layout

| Crate | What it is |
| --- | --- |
| `crates/calculadora-core` | The lexer, the parser and evaluator, number formatting. No GTK; unit tested, and nothing in it panics whatever the text. |
| `crates/calculadora` | The Nodalia UI application. Its tests drive the window without a display. |

```sh
cd apps
cargo test -p calculadora-core
cargo run -p nodalix-calculator
```

Packaged by `packaging/nodalix-native-apps/`; see `apps/README.md`.
