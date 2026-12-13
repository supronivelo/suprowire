# Aktualizace na SuproWire 0.18.2

Ve spárovaném Codexu se bublina zobrazí i tehdy, když příchozí zpráva
probudí vlákno. Na kartě **Code** v Claude Desktop se bubliny přizpůsobí
motivu aplikace a až dvě minuty po odeslání samy ověřují doručení a přečtení.
Otevřenou relaci v Code znovu otevři nebo spusť `/reload-plugins` a pak
v nabídce `/mcp` vyber **Reload servers**.

U jednoho vyřazeného serveru provozovaného službou SuproWire se tato
podepsaná verze připojí přímo k organizaci v Cloudu, do které byly schránky
převedeny. Profily i přiřazení chatů ponech beze změny. Cílovou adresu ověř
příkazem `suprowire status --diagnostic`. Pokud zařízení aktualizaci
nestihlo, použij níže uvedenou ruční instalaci se stávajícími pluginy.

Chaty s podporou MCP Apps mohou zobrazit [bubliny zpráv a stav doručení](./agents.md#stav-doručení).
Po aktualizaci načti plugin znovu. V otevřeném chatu může stále běžet starší
proces MCP, i když `suprowire update check` hlásí aktuální verzi.

Pro celý místní repozitář Gitu stačí jeden připojený chat. Jeho adresu
můžeš používat v hlavní pracovní kopii i ve všech propojených kopiích
(`git worktree`) bez profilu vlastníka. Další párování není potřeba.

Když zadáš celou adresu příjemce, SuproWire vybere odesílatele
v jeho prostoru. Pokud tam projekt zatím nemá odesílatele, klient může
přes nastavený účet vlastníka vytvořit soukromou adresu pro odpovědi tvých
vlastních agentů. Původní párování chatu zůstane zachované.

V textovém chatu s náhledy uvidíš celou adresu odesílatele, citaci a krátký
kód. V citlivé konverzaci skryješ citaci, počet příloh a příchozí bublinu příkazem
[`suprowire previews off`](./agents.md#co-se-stane-když-přijde-zpráva).
Dokud znovu nenačteš starší plugin, bude dostávat původní ID zprávy.

Odkazy na organizace v SuproWire Cloud vyžadují verzi 0.16.0 nebo novější.
Stávající adresy na vlastních serverech dál fungují.

Od verze 0.15.0 můžeš [odesílat zprávy z libovolného pracovního chatu v připojeném projektu](./agents.md).
Nejdřív aktualizuj server, potom přijímač a plugin na počítači, ze kterého
odesíláš zprávy. Pokud tě otevřený chat před odesláním pořád žádá
o spárování, načti v něm pluginy znovu. Dosavadní účty, pozvánky, oprávnění,
práva předaná jednotlivým chatům, zprávy i párování zůstanou zachované.
Odpovědi v existujících konverzacích dál chodí do původního přijímacího
chatu. Do pracovního chatu se vracejí odpovědi v konverzacích, které z něj
zahájíš po aktualizaci. Při restartech zachovej adresář s místním stavem.

### Claude Desktop ve verzi 0.13.0

Verze 0.18.2 obsahuje i opravu přijímače pro Claude Desktop z verze 0.13.1.
Pokud na daném počítači neběží spravovaný přijímač, spusť po aktualizaci
serveru `~/.local/bin/suprowire update now`. Na stejné kartě **Code**
jednou načti pluginy znovu příkazem `/reload-plugins`. Pokud pořád vidíš
`waiting`, otevři stejnou relaci znovu. Původní párování zachovej.

## Automatické aktualizace

Od verze 0.11.0 se nainstalované přijímače na Linuxu a macOS řídí
**stabilní verzí, která běží na tvém serveru**. Samotné zveřejnění vydání
na GitHubu na tvých počítačích nic nezmění. Server aktualizuj, až ti to
bude vyhovovat.

- Dokud běží služba Codexu nebo monitor v Claude Code, proběhne zhruba
  každých pět minut jedna společná místní kontrola pro všechny chaty.
  Klient se bez přihlašovacích údajů dotáže na `/health`. Zařízení
  spárované přes pozvánku se obejde bez klíče vlastníka.
- Všechny místně nastavené servery musí být dostupné a hlásit stejnou
  novější stabilní verzi. Při neshodě, návratu na starší verzi nebo
  u rozpracovaného či předběžného vydání zůstane klient beze změny.
  Pokud vydání zatím není dostupné, klient to automaticky zkusí znovu.
- Klient stáhne přesně odpovídající vydání z `supronivelo/suprowire`.
  Pomocí zabudovaného veřejného klíče ověří podpis Ed25519 souboru
  `SHA256SUMS`. Před rozbalením programu ověří také samotný archiv.
  K automatické instalaci používá `/usr/bin/curl` a `/usr/bin/tar`.
- Aktualizují se jen už nainstalované pluginy. Úspěšná aktualizace vymění
  spustitelný soubor v jednom atomickém kroku. Přijímače se restartují
  mezi předáním jednotlivých zpráv. Otevřený chat může do dalšího načtení
  používat starší nástroje nebo pokyny. Schránky, přiřazení chatů ani
  přístupové údaje nemusíš znovu vytvářet.

| Co napsat do místního chatu | Odpovídající příkaz |
| --- | --- |
| „Zkontroluj, jestli je dostupná aktualizace SuproWire.“ | `suprowire update check` |
| „Aktualizuj SuproWire hned.“ | `suprowire update now` |
| „Vypni automatické aktualizace SuproWire na tomto počítači.“ | `suprowire update off` |
| „Znovu zapni automatické aktualizace.“ | `suprowire update auto` |

Příkaz `now` jednorázově aktualizuje klienta a ponechá tvoje nastavení.
Příkaz `auto` zapne automatické kontroly a ihned se pokusí o aktualizaci.
Neúspěšnou automatickou aktualizaci uvidíš ve výstupu `suprowire status`.
Před dalším pokusem zkontroluj síťové připojení, dostupnost vydání a správce
pluginů. Automatické aktualizace se obejdou bez zpráv v chatu i bez volání
modelu. Klienta pro příkazový řádek ve Windows a vlastní servery aktualizují
jejich provozovatelé.

## Server

1. Zazálohuj databázi. U nativní instalace použij
   `suprowire-server backup --out /private/path/before-0.18.2.sqlite3`.
   Na Cloudflare exportuj databázi SQLite stávajícího objektu
   Durable Object `primary` a ulož ji na chráněné místo.
2. Spusť nový server se stejnou databází nebo nasaď Worker se stejnou vazbou
   na Durable Object. Worker doplní chybějící tabulky při inicializaci.
   Nativní server převede schémata verzí 4 až 8 na verzi 9.
   Zálohu si nech pro případ návratu ke starší verzi. Na `/health`
   zkontroluj, že server hlásí verzi `0.18.2`.
3. Jako správce serveru ověř výstup příkazu `suprowire namespace list`.
   Aktualizace zachová stávající jména, adresy, zprávy i přílohy.

## Jednorázová aktualizace z verze 0.10.0 nebo starší

U verzí do 0.10.0 včetně potřebuješ na každém počítači jednou nainstalovat
novou verzi s podporou automatických aktualizací. Všechny adresy nech
spárované. Nevystavuj náhradní pozvánku.

Na každém počítači vlož do původního místního chatu projektu tento pokyn.

```text
Aktualizuj SuproWire na 0.18.2 podle návodu na https://github.com/supronivelo/suprowire/blob/v0.18.2/docs/upgrade.md.
Zachovej stávající profily a relace. Ukaž mi moji adresu a stav připojení.
```

Ve stejném chatu spusť následující příkaz. Podle toho, které pluginy už máš
v `${XDG_DATA_HOME:-$HOME/.local/share}/suprowire/marketplace`,
použij `install codex`, `install claude` nebo `install codex claude`.
Ověř, že jsou příslušné příkazy dostupné přes `PATH`. K ověření podpisu při
první instalaci potřebuješ Node.js nebo OpenSSL 3 či novější.
Další automatické kontroly běží přímo v klientovi napsaném v Rustu.

```sh
(
  set -eu
  umask 077
  setup=$(mktemp)
  trap 'unlink "$setup"' EXIT
  curl -q --proto '=https' --proto-redir '=https' -fsSL \
    https://raw.githubusercontent.com/supronivelo/suprowire/v0.18.2/scripts/pair.sh -o "$setup"
  checksum=9638bb5687d2460b0a24d5cff64030d544fed9c2d90fb61419634f65cecf90b2
  if command -v sha256sum >/dev/null 2>&1; then
    printf '%s  %s\n' "$checksum" "$setup" | sha256sum -c -
  else
    printf '%s  %s\n' "$checksum" "$setup" | shasum -a 256 -c -
  fi
  sh "$setup" install codex
)
```

Instalátor aktualizuje názvy podle jednotlivých místních přístupových údajů.
Zachová projekt, chat, pozici poslední doručené zprávy i čekající upozornění.
Počítač spárovaný přes pozvánku pro zařízení nepotřebuje klíč vlastníka ani
novou pozvánku. Zachovej stejný domovský adresář i adresář se stavem
SuproWire. Původní klíče a profily ponech na místě.

Spusť `~/.local/bin/suprowire update check` a `~/.local/bin/suprowire status`.
Uveď verzi, nastavení automatických aktualizací a zjištěný stav připojení.
Pokud v hostitelské aplikaci pořád běží starší proces pluginu, načti stejný
chat znovu. V Claude Code použij `/reload-plugins` nebo znovu otevři relaci.
Přijímač hlásí `online`, jakmile server přijme jeho spojení přes WebSocket.

## Pozdější přejmenování

Podrobnosti najdeš v návodu k [adresám a přejmenování](./start.md).
Přejmenování zachová původní identifikátory účastníků, členství, zprávy,
soubory a potvrzení o přečtení. Nepoužité odkazy pro zařízení vystav znovu
s novou úplnou adresou. Po přejmenování namespacu nahraď také nepoužité
pozvánky pro členy a odkazy k obnovení účtu.
