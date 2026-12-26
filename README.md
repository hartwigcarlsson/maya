# Maya

Maya är ett ekonomi- och bokföringssystem för svenska företag och organisationer. Det är byggt för att sköta ekonomin i ett eget företag och kunna hantera fler företag och organisationer vid sidan av det.

- **AI föreslår, du godkänner.** Maya har ett webbgränssnitt och en MCP-server, så att så mycket som möjligt kan skötas via AI. Inget bokförs, betalas eller skickas förrän användaren har godkänt det.
- **Lättviktigt.** Hela systemet är skrivet i Rust, med [Leptos](https://leptos.dev/) för webbgränssnittet.
- **Self-contained.** All data ligger i en SQLite-databas. Inga externa tjänster behövs för att köra Maya.

> Maya byggs steg för steg. I dag finns servern och inloggning med passkeys. Själva bokföringen kommer i de följande stegen, se [Steg](#steg).

## Kom igång

### Det här behövs

- Rust. Versionen och WASM-målet står i `rust-toolchain.toml` och installeras av `rustup` automatiskt.
- [cargo-leptos](https://github.com/leptos-rs/cargo-leptos), som bygger servern och webbläsardelen tillsammans:

  ```bash
  cargo install cargo-leptos --locked
  ```

- Node 22.5 eller senare och Chrome eller Chromium, bara för webbläsartesterna.

### Starta

```bash
cargo leptos watch
```

Maya nås då på <http://localhost:3000>. Första gången finns inget konto, och servern skriver en engångskod i terminalen. Öppna adressen och skapa det första kontot med koden och en passkey.

För ett release-bygge med webbfilerna inbäddade i programmet:

```bash
cargo leptos build --release --precompress
./target/release/maya
```

## Inställningar

Alla inställningar går att ge som flagga eller miljövariabel.

| Flagga | Miljövariabel | Standard | Betydelse |
|---|---|---|---|
| `--listen` | `MAYA_LISTEN` | `127.0.0.1:3000` | Adress och port som servern lyssnar på |
| `--data-dir` | `MAYA_DATA_DIR` | `./data` | Katalog där databasen ligger |
| `--public-url` | `MAYA_PUBLIC_URL` | `http://localhost:<port>` | Adressen som användarna öppnar Maya på |
| `--log-level` | `MAYA_LOG_LEVEL` | `info` | `error`, `warn`, `info`, `debug` eller `trace` |

Passkeys kräver HTTPS med ett värdnamn, eller `localhost`. De är bundna till värdnamnet i `--public-url`: byts adressen behöver varje användare en ny passkey.

### Engångskoder

```bash
maya registration-code                        # kod för ett nytt konto
maya registration-code --email anna@example.se  # ny passkey till en befintlig användare
```

Kommandot fungerar medan servern körs och använder samma `--data-dir` som servern.

### Adresser

| Sökväg | Innehåll |
|---|---|
| `/` | Webbgränssnittet |
| `/mcp` | MCP-servern |
| `/healthz` | Hälsokontroll |

## Utveckling

### Struktur

| Crate | Innehåll |
|---|---|
| `crates/maya-core` | Kärnan: databas, migrationer och logik. Känner inte till HTTP, Leptos eller MCP. |
| `crates/maya-app` | Webbgränssnittet: HTML-skalet, routern och sidorna. |
| `crates/maya-frontend` | Startpunkten i webbläsaren. Byggs bara för WASM. |
| `crates/maya-server` | Programmet `maya`: HTTP-servern, MCP-servern och kommandoraden. |

Övrigt:

- `docs/specs` – specen för varje steg.
- `docs/plans` – implementationsplanen för varje steg.
- `docs/design-system` – designsystemet. Börja i [`docs/design-system/README.md`](docs/design-system/README.md).
- `tests/browser` – webbläsartester som kör acceptanstesten i specerna mot Chromium.
- `.sqlx` – sparade query-beskrivningar, så att sqlx kan kontrollera queries utan databas.

### Tester och kontroller

Samma kontroller som i CI:

```bash
cargo fmt --all --check
cargo clippy --locked --all-targets -- -D warnings
cargo clippy --locked -p maya-frontend --target wasm32-unknown-unknown -- -D warnings
cargo test --locked
cargo leptos build --cargo-locked && node --test 'tests/browser/*.test.mjs'
```

### Konventioner

- Verksamhetstermer skrivs på svenska, till exempel "verifikat". Tekniska termer skrivs på engelska, till exempel "query". Det gäller både kod och text.
- Gränssnittet använder bara tokens ur designsystemet, inga hårdkodade färger eller mått.
- Ikoner kommer från [Lucide](https://lucide.dev/).

Mer om arbetssättet står i [`AGENTS.md`](AGENTS.md).

## Steg

Varje steg får först en spec och sedan en plan.

| Steg | Spec | Plan |
|---|---|---|
| 001 En fungerande server | [spec](docs/specs/001-fungerande-server.html) | [plan](docs/plans/001-fungerande-server.html), klar |
| 002 Inloggning med passkeys | [spec](docs/specs/002-inloggning-med-passkeys.html) | [plan](docs/plans/002-inloggning-med-passkeys.html), klar |

## Licens

Maya är licensierat under GNU Affero General Public License v3.0. Se [LICENSE](LICENSE).
