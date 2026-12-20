# AGENTS.md: Maya

## Designsystem

Designsystemet finns under `docs/design-system`. Börja i `docs/design-system/README.md`.

- `tokens.json` är källan för färger, typografi, avstånd och mått. `tokens.css` genereras från den och ska inte redigeras för hand.
- `komponenter.md` beskriver komponenterna, `components.css` är referens-CSS för dem.
- Använd tokens i all gränssnittskod, inga hårdkodade färger eller mått.
- Ikoner hämtas från [Lucide](https://lucide.dev/). Rita inga egna ikoner och använd inga andra ikonbibliotek. Regler och storlekar står under "Ikoner" i `README.md`.
