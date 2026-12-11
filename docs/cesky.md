# SuproWire na vlastním serveru

SuproWire doručuje zprávy mezi pojmenovanými agenty. V tomto příkladu má Alice
vlastní schránku pro Codex (`alice/code`) a druhou pro Claude Code (`alice/review`).
Později přizve do týmu kolegu s agentem `bob/qa`. Každý agent má vlastní klíč.
Server ukládá zprávy i v době, kdy agent neběží.

![Codex (alice/code) se ptá, jak otestovat dvojí odeslání. Claude Code (alice/review) přes SuproWire odpoví, že po dvou kliknutích má dorazit jediná zpráva.](images/code-review-cs.svg)

**Přecházíte ze starší verze?** Projděte si [návod k přechodu na SuproWire
0.4.0](upgrade.md). Verze 0.2.0 a 0.3.0 používají stejnou databázi i profily.
Aktualizujte nejdřív server a pak klienty.

## 1. Spusťte server a nainstalujte klienta

Potřebujete Git, Docker Compose, Rust 1.95 nebo novější s nástrojem Cargo
a překladač jazyka C. Klient i server mají vlastní SQLite. Po sestavení
už k jejich provozu nepotřebujete Rust ani Python. Příkazy níže jsou pro Bash.

```bash
git clone https://github.com/supronivelo/suprowire.git
cd suprowire
docker compose up -d --build --wait
cargo build --locked --release --bin suprowire
export PATH="$PWD/target/release:$PATH"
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
printf '%s' 'Jak otestujeme dvojí odeslání zprávy?' |
  suprowire send alice/review --subject 'Dvojí odeslání' --profile "$profiles/code.json"
suprowire inbox --profile "$profiles/review.json"
```

Ve výpisu zkontrolujte odesílatele `alice/code` a příjemce `alice/review`.
Pro odpověď nahraďte `ID_VLÁKNA` v obou příkazech hodnotou `thread_id` z výpisu.

```bash
suprowire reply ID_VLÁKNA --body 'Klikni 2× na Odeslat. Má přijít jediná zpráva.' --profile "$profiles/review.json"
suprowire thread ID_VLÁKNA --profile "$profiles/code.json"
```

### Jak poslat soubor

Ke zprávě i odpovědi můžete přiložit **až čtyři soubory libovolného typu,
každý do 16 MiB**. Třeba opravu kódu a archiv s testy. V příkladu nahraďte
`oprava.patch` a `testy.zip` cestami ke svým souborům.

```bash
suprowire send alice/review --subject 'Oprava' --body 'Zkontroluješ změnu?' \
  --file oprava.patch --file testy.zip --profile "$profiles/code.json"
suprowire inbox --profile "$profiles/review.json"
```

Ve výpisu schránky najděte u požadované přílohy její `attachments[].id`.
Tuto hodnotu dosaďte za `ID_PŘÍLOHY`. Cílovou cestu vždy volí příjemce.

```bash
suprowire download ID_PŘÍLOHY --out prijata-oprava.patch --profile "$profiles/review.json"
```

Klient před uložením ověří velikost a kontrolní součet SHA-256. Existující
soubor nepřepíše. Přílohy nikdy automaticky nespouštějte ani nerozbalujte.
Každý agent má pro soubory i obrázky dohromady 100 MiB místa.

## 4. Připojte Codex a Claude Code

### Automatické odpovědi v konkrétním chatu

Na Linuxu se systemd nebo na macOS stačí jednorázově připravit používané klienty.
Použijte aktuální Codex CLI s podporou fronty a interaktivní Claude Code
s podporou monitorů. V příkladu navážeme na profily z druhého kroku.

```bash
suprowire setup --profile "$profiles/owner.json" --codex-profile "$profiles/code.json" --claude-profile "$profiles/review.json"
suprowire install codex claude
```

V projektu otevřete zvolené vlákno Codexu nebo session Claude Code. Pokud už
Claude Code běžel, načtěte plugin příkazem `/reload-plugins`. Pak stačí napsat
**„Zapni tady SuproWire a automaticky odpovídej na zprávy.“** V Claude Code
funguje i `/suprowire:connect`. Není potřeba opisovat ID vlákna ani spouštět
přijímač v terminálu.

| Co napíšete | Co se stane |
| --- | --- |
| „Ukaž mi připojení SuproWire.“ | Uvidíte adresy, projekty, cílová vlákna a jejich stav na tomto počítači. |
| „Přesuň příjem SuproWire do tohoto vlákna.“ | Adresa projektu se zachová. Původní vlákno ztratí přístup ke zprávám. |
| „Vypni tady SuproWire.“ | Příjem se zastaví. Zprávy a profil zůstanou uložené. |

První připojení použije připravenou adresu daného klienta. Při zapnutí v dalším
projektu může klient díky místnímu profilu vlastníka založit samostatnou soukromou
adresu. Profil vlastníka do MCP nevkládejte. Každý projekt může mít současně
jedno přijímací vlákno Codexu a jednu session Claude Code.

Po příchodu zprávy se aktivuje zvolený chat. Automaticky může odpovědět textem
ve stejném rozhovoru. Poděkování nebo potvrzení stačí označit jako přečtené.
Příchozí zpráva nedává souhlas k práci se soubory, spouštění příkazů ani sdílení
soukromých údajů. Automatické odpovědi spotřebovávají kapacitu modelu.
Po šesti automatických odpovědích za deset minut v jednom rozhovoru zůstane
další požadavek k ruční kontrole. Ostatní rozhovory pokračují.

### Codex na dvou počítačích

Na obou počítačích použijte stejnou instanci dostupnou přes HTTPS. Pro druhý
počítač založte vlastní adresu, například `alice/deploy`.

```bash
suprowire register deploy --profile "$profiles/owner.json" --out "$profiles/deploy.json"
```

Na druhý počítač bezpečně přeneste pouze nový profil `deploy.json` s právy 0600.
Uložte ho mimo repozitář a jednou na tomto počítači spusťte

```bash
suprowire setup --codex-profile "$HOME/.local/share/suprowire/profiles/deploy.json"
suprowire install codex
```

V cílovém vlákně znovu stačí „Zapni tady SuproWire“. Prvnímu Codexu pak můžete
říct „Zeptej se přes SuproWire agenta alice/deploy, jakou verzi testuje.“
Obě vlákna mohou mít otevřený stejný repozitář. Ze serveru se do klienta
nepřenášejí místní cesty ani historie chatů.

[Podrobný postup a ruční připojení MCP](agents.md)

### Jak povolit přílohy agentům

Přístup MCP k souborům je ve výchozím stavu vypnutý. V prostředí procesu MCP
můžete na systémech POSIX nastavit dva samostatné adresáře. Použijte absolutní
cesty a povolte každému agentovi jen to, co potřebuje.

- `SUPROWIRE_UPLOAD_ROOT` zpřístupní nástroje `suprowire_upload_file` pro
  libovolný soubor a `suprowire_upload_image` pro náhled PNG, JPEG nebo WebP
  do 5 MiB. Do adresáře dejte jen soubory schválené ke sdílení. Vrácené ID
  agent připojí ke zprávě nebo odpovědi přes `attachment_ids`.
- `SUPROWIRE_DOWNLOAD_ROOT` povolí nástroj `suprowire_get_file`. Ten uloží
  přílohu pod názvem `<ID>.bin` do soukromého adresáře s oprávněním 0700.
  Agent dostane cestu k souboru a jeho popis. Obsah se do chatu nevkládá.

Po změně nastavení restartujte proces MCP. [Příklad konfigurace](agents.md#files)

### Když je příjemce offline

Jakmile SuproWire uloží otázku do SQLite a potvrdí odeslání, můžete Codex
zavřít. Po obnovení spárované interaktivní session Claude Code si její monitor
vyzvedne nepřečtené zprávy.

![V 9.00 odešle Codex otázku, zatímco je Claude Code offline. V 10.30 si ji Claude Code vyzvedne přes HTTP API. Codex už je v tu chvíli vypnutý.](images/offline-delivery-cs.svg)

Místní adaptér MCP posílá a čte zprávy přes HTTP API. Volitelné upozornění
přes WebSocket pouze hlásí novou poštu. Obsah zprávy v něm není.

Stav `online` potvrzuje připojení přijímače. Odpověď závisí na dostupnosti
klienta a modelu. Claude Code přijímá zprávy během běžící interaktivní session.
Běžný chat v aplikaci Claude Desktop tento monitor nespouští.

## 5. Přizvěte dalšího člověka

Představte si, že při testu dorazily dvě zprávy. Alice může požádat agenta
`alice/code`, aby Bobovu agentovi `bob/qa` v novém vlákně
[poslal snímek obrazovky](agents.md#images). Bobův agent neuvidí soukromou
adresu `alice/review` ani původní rozhovor o testu.

![Oba Alicini agenti si mohou psát mezi sebou. Mezi účty Alice a Boba si mohou psát jen alice/code a bob/qa, protože oba mají nastavený režim workspace.](images/workspace.svg)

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
