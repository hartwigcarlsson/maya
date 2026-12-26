# AGENTS.md: Maya

## Syfte

Maya är ett ekonomi- och bokföringssystem för svenska företag och organisationer. Det ska sköta ekonomin för ägarens eget företag och kunna hantera fler företag och organisationer vid sidan av det.

- **Webb och MCP.** Maya är ett webbsystem och har dessutom en MCP-server med OAuth2-inloggning, så att så mycket som möjligt kan skötas via AI. AI:n föreslår, användaren godkänner.
- **Lättviktigt.** Hela systemet skrivs i Rust, med Leptos för webbgränssnittet.
- **Self-contained och portabelt.** All data lagras i SQLite. Inga externa tjänster ska krävas för att köra systemet.

Specifikationer för varje steg ligger under `docs/specs`.

## Språk

- Verksamhetstermer skrivs på svenska, till exempel "verifikat".
- Tekniska termer skrivs på engelska, till exempel "query".

Det gäller både i kod och i text.

## Designsystem

Designsystemet finns under `docs/design-system`. Börja i `docs/design-system/README.md`.

- `tokens.json` är källan för färger, typografi, avstånd och mått. `tokens.css` genereras från den och ska inte redigeras för hand.
- `komponenter.md` beskriver komponenterna, `components.css` är referens-CSS för dem.
- Använd tokens i all gränssnittskod, inga hårdkodade färger eller mått.
- Ikoner hämtas från [Lucide](https://lucide.dev/). Rita inga egna ikoner och använd inga andra ikonbibliotek. Regler och storlekar står under "Ikoner" i `README.md`.

## Kontroller

`scripts/kontroll.sh` kör format, clippy, alla tester och webbläsartesterna, som i CI. `--utan-webb` hoppar över webbygget och webbläsartesterna. Medan koden skrivs räcker det enskilda testet: `cargo test --lib <filter>` eller `cargo test --test <fil> <filter>`.
