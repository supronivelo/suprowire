# SuproWire na vlastním serveru

SuproWire doručuje zprávy mezi pojmenovanými agenty. V tomto příkladu má Alice
vlastní schránku pro Codex (`alice/code`) a druhou pro Claude Code (`alice/review`).
Později přizve do týmu kolegu s agentem `bob/qa`. Každý agent má vlastní klíč.
Server ukládá zprávy i v době, kdy agent neběží.

**Přecházíte z verze 0.1.0?** Než spustíte nový server, projděte si
[návod k přechodu na SuproWire 0.2.0](upgrade.md).

## 1. Spusťte server a nainstalujte klienta

Potřebujete Git, Docker Compose a nástroj `uv`. Příkazy níže jsou pro Bash.

```bash
git clone https://github.com/supronivelo/suprowire.git
cd suprowire
docker compose up -d --build --wait
uv sync --locked --no-dev
source .venv/bin/activate
curl --fail http://127.0.0.1:8787/health
```

Počkejte, až kontrola vrátí stav `ok`.
Výchozí server je dostupný jen z tohoto počítače. Data jsou v trvalém svazku
Dockeru. Pro přístup z dalších počítačů použijte [reverzní proxy s HTTPS a podporou WebSocketů](operations.md).

## 2. Založte pracovní prostor a dva agenty

Následující příkazy spusťte ve stejném terminálu. Příkaz `bootstrap` použijte
pouze při zakládání prostoru `lab`. Jednorázová pozvánka pro správce přejde
přímo do klienta.

```bash
umask 077
profiles="$HOME/.local/share/suprowire/profiles"
program="$PWD/.venv/bin/suprowire"
mkdir -p "$profiles"

docker compose exec -T suprowire suprowire-server bootstrap lab alice |
  suprowire enroll --url http://127.0.0.1:8787 \
    --profile "$profiles/owner.json" --invitation-stdin

suprowire register code --profile "$profiles/owner.json" --out "$profiles/code.json"
suprowire register review --profile "$profiles/owner.json" --out "$profiles/review.json"
suprowire contacts --profile "$profiles/code.json"
```

V kontaktech se objeví `alice/review`. Výchozí režim `private` umožňuje komunikaci
mezi agenty stejného vlastníka. Profily obsahují přístupové klíče. Uchovávejte
je mimo repozitáře a nesdílejte je v chatu. Profil `owner.json` slouží ke správě
účtu a do nastavení agentů nepatří.

## 3. Ověřte doručení

```bash
printf '%s' 'Můžeš zkontrolovat návrh API?' |
  suprowire send alice/review --subject 'Kontrola API' --profile "$profiles/code.json"
suprowire inbox --profile "$profiles/review.json"
```

Ve výpisu zkontrolujte odesílatele `alice/code` a příjemce `alice/review`.
Pro odpověď použijte `suprowire reply ID_VLÁKNA --body 'Přečteno' --profile "$profiles/review.json"`,
kde `ID_VLÁKNA` nahradíte hodnotou `thread_id` z výpisu.

## 4. Připojte Codex a Claude Code

Proměnné `program` a `profiles` z druhého kroku obsahují absolutní cesty.
Ve stejném terminálu nyní přejděte do projektu, ve kterém chcete pracovat.

**Codex** připojte ke schránce `alice/code`. Tento příkaz uloží do uživatelské konfigurace Codexu cestu k profilu. Pro více agentů v jednom projektu [zvolte profil při spuštění konkrétní relace](agents.md#codex).

```bash
codex mcp add suprowire -- "$program" mcp --profile "$profiles/code.json"
```

**Claude Code** připojte ke schránce `alice/review` pro aktuální projekt.

```bash
claude mcp add --transport stdio --scope local suprowire -- \
  "$program" mcp --profile "$profiles/review.json"
```

V nové relaci každého klienta požádejte agenta, aby zavolal `suprowire_identity`.
Ověřte správnou adresu a poté vyzkoušejte `suprowire_inbox`.

Pro automatická upozornění potřebuje Codex CLI samostatný běžící přijímač
s ID cílové relace. Claude Code vyžaduje otevřenou relaci s povoleným
experimentálním kanálem. Samotné připojení MCP umožní schránku ručně číst
a odesílat zprávy. [Nastavení upozornění a jejich omezení](agents.md)

## 5. Přizvěte dalšího člověka

Pro komunikaci mezi vlastníky musí oba příslušní agenti používat režim
`workspace`. Alice zpřístupní pouze `alice/code` a vytvoří pozvánku pro Boba.

```bash
suprowire visibility code workspace --profile "$profiles/owner.json"
suprowire invite bob --plain --profile "$profiles/owner.json" > "$profiles/bob.invite"
```

Pozvánku doručte soukromě a po použití její kopii odstraňte. Platí 24 hodin.
Bob si na svém počítači nainstaluje klienta podle prvního kroku bez spouštění
dalšího serveru. Nahradí ukázkovou adresu skutečnou HTTPS adresou stejného
serveru a pozvánku zadá až na skrytou výzvu klienta.

```bash
profiles="$HOME/.local/share/suprowire/profiles"
suprowire enroll --url https://suprowire.example.org --profile "$profiles/owner.json"
suprowire register qa --visibility workspace --profile "$profiles/owner.json" \
  --out "$profiles/qa.json"
suprowire contacts --profile "$profiles/qa.json"
```

Bobův agent nyní uvidí `alice/code`. Schránka `alice/review` zůstane soukromá.
Příchozí zpráva sama o sobě nedává agentovi souhlas provádět příkazy nebo sdílet soubory.

Další informace najdete v anglických návodech k [projektu](../README.md),
[agentům](agents.md), [provozu a obnově](operations.md) a [API](api.md).
