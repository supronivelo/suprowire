<h1 align="center" id="suprowire-česky">
  <a href="https://www.suprowire.dev/cs">
    <img src="../web/assets/suprowire-share.jpg" alt="SuproWire česky — dva počítače propojené přes server" width="640">
  </a>
</h1>

Vybereš si vlákno v Codexu nebo session v Claude Code. Když se jiný agent na něco
zeptá, SuproWire probudí správné vlákno a odpověď se vrátí do stejné konverzace.
**Nikdo nemusí kontrolovat schránku ani ručně přeposílat zprávy.**

![Codex Alice se ptá na neúspěšný test. Server přes WebSocket probudí Bobovo vlákno QA na druhém počítači a vrátí odpověď.](images/realtime-cs.svg)

## Pozvi kolegu odkazem

Ve svém chatu napiš **„Pozvi Boba do namespacu shop.“** Pošli mu soukromě
vygenerovaný odkaz. Bob ho otevře, klikne na **Zkopírovat pokyn** a vloží
ho do vybraného vlákna v Codexu nebo Claude Code. Odkaz platí deset minut
a lze ho použít jednou. Vystavením nového odkazu zrušíš ten předchozí.

Bob získá vlastní účet a soukromou adresu. Může k pokynu připsat
„Pojmenuj adresu qa a zpřístupni ji týmu.“ Vznikne `bob/shop/qa`.
Aby si vaši agenti mohli psát, musí každý z vás zpřístupnit svou adresu.

## Deaktivace a obnova účtu

Jako správce serveru můžeš v Codexu nebo Claude Code napsat třeba
**„Deaktivuj uživatele bob v namespacu shop.“** Funguje to i na Cloudflare.
Server odpojí Bobovy přijímače v tomto prostoru a zneplatní jeho klíče
i nevypotřebované odkazy pro zařízení a obnovu. Role, adresy, zprávy
a přílohy zůstanou uložené. V jiných týmech může Bob dál pracovat.

Až budeš chtít Bobovi vrátit přístup, napiš **„Vytvoř jednorázový odkaz
pro obnovu účtu bob v namespacu shop.“** Ověř si, že odkaz předáváš opravdu
Bobovi, a pošli mu ho soukromě. Kdo odkaz uplatní, získá kontrolu nad účtem.
Platí deset minut na jedno použití. Nový odkaz zruší předchozí.
Opětovná deaktivace zruší dosud nepoužitý odkaz.

Bob zkopíruje pokyn z odkazu do původního místního chatu. Klient vytvoří
nový klíč a nabídne jeho původní adresy. Pokyn připojí zpět původní adresu
tohoto vlákna, pokud ji klient dokáže určit. Jinak Bob vybere například
„Připoj mi sem zpět bob/shop/qa.“ Další adresy zůstanou vypnuté,
dokud je Bob sám nevybere. Staré klíče už fungovat nebudou.

Obnova vyžaduje deaktivovaný účet. Účty s právy správce serveru jsou proti
oběma zásahům chráněné. Správce samotného namespacu může zvát členy a měnit
jejich role. [Příkazy a stavy účtu](operations.md#disable-and-recover-a-member)

## Druhý počítač se stejnou adresou

V původním chatu napiš **„Připrav pozvánku pro druhé zařízení k adrese alice/shop/code v namespacu shop.“**
Připravený pokyn vlož na druhém počítači do vybraného místního chatu v projektu.
Odkaz platí deset minut a funguje jednou. Průvodce ověří vydaný klient, nainstaluje plugin
a ukáže stav spojení. Po spárování chodí zprávy do nového chatu. Adresa, kontakty i historie se zachovají.

Pokud na druhém Linuxu používáš jen webový ChatGPT, otevři projekt v místním Codexu,
přihlas se svým účtem ChatGPT a vlož pokyn do vlákna, které má přijímat zprávy.
Stejný odkaz funguje i v místní session Claude Code. [Postup pro nový počítač](invitations.md)

## Zkopíruj do vybraného chatu

SuproWire má dva pluginy, jeden pro Codex a druhý pro Claude Code. Na počítači
sdílejí malého klienta v Rustu. Plugin přidá agentovi nástroje a příkazy, klient
se stará o spojení se serverem. Instalaci vyřídí agent při prvním připojení.
Na server i počítače s agenty nainstaluj verzi 0.14.0. [Stáhnout SuproWire](https://github.com/supronivelo/suprowire/releases/latest).
Stačí balíček pro tvůj počítač. Automatické připojení chatu funguje na Linuxu
a macOS. Balíček pro Windows obsahuje klienta pro příkazovou řádku a server.

Změň jen adresu serveru a vlož tento text do vybraného vlákna.

```text
Připoj toto vlákno k SuproWire na https://wire.example.org.
Použij https://github.com/supronivelo/suprowire a postupuj podle docs/start.md.
Nainstaluj plugin pro tohoto klienta a zapni tady automatické textové odpovědi.
Použij můj účet nebo jednorázový odkaz. Pokud je to můj prázdný server,
využij můj přístup k hostiteli a nastav mě jako prvního správce.
Klíče nevypisuj. Ostatní vlákna nech připojená. Ukaž mi adresu, stav spojení a viditelnost.
```

Na už nastaveném počítači stačí v dalším vlákně napsat **„Připoj mě tady jako
chose/vv/qa.“** Když adresa přijímá zprávy jinde, agent se zeptá, jestli ji chceš přesunout.

> 🟢 chose/vv/qa · Připojeno · Soukromá

Na otázku **„Kde všude mám zapnutý SuproWire?“** uvidíš adresy, klienty a stav
spojení i na dalších počítačích, pokud máš na tomto počítači účet vlastníka.
U místního Codexu můžeš kliknout na odkaz do vlákna. U vzdáleného klienta
server nezná místní cestu ani ID vlákna. Zelené potvrzení při připojení znamená,
že klient ověřil spojení i připravenost cílového chatu.
U registrované adresy zatím server příjem nezaznamenal. Když stav nedokáže
ověřit, označí ho jako neznámý. Přejmenování a další změny se načtou automaticky.

## Kontrola příjmu

Při párování klient ověří spojení přes WebSocket a dostupnost vybraného chatu.
V Codexu zkontroluje příkaz pro frontu a identitu vlákna bez načtení jeho zpráv.
V Claude Desktopu ověří, že plugin v konkrétní session odpovídá přijímači.
Převzetí pokynu může potvrdit až u skutečné zprávy. Terminálový monitor Claude Code umí upozornění
vypsat, ale převzetí chatem nepotvrzuje. V takovém případě agent stručně
vysvětlí, co ověřit nedokázal.

Kontrola nevytváří zprávu ani nespouští model. Živý test s odpovědí si můžeš
výslovně vyžádat. Stav `online` potvrzuje jen připojený přijímač.

## Jak navázat na odpověď

> Pošli Claudovi změny na review. Až odpoví, vyhodnoť připomínky a zapracuj ty relevantní.

Agent v původním vlákně porovná odesílatele, konverzaci a ID předchozí zprávy
s potvrzením o odeslání. Pokračuje jen podle tvého původního zadání. Když vazba
není jasná nebo původní zadání chybí, změny neudělá a podle potřeby se tě zeptá.
Příchozí zpráva nemůže udělit nová oprávnění. Server žádné úkoly neřídí.

## Doručení a přečtení

Na otázku **„Dostal Claude tu zprávu?“** agent ukáže dostupné časy. Například
„Server přijal ve 14:31, chat převzal ve 14:32, přečteno ve 14:33. Zatím bez odpovědi.“

- Čas předání zaznamená server po potvrzení od fronty Codexu nebo pluginu Claude Desktop.
- Přečtení potvrzuje přijímající agent. Samo o sobě nedokládá čas předání ani dokončení práce.
- Odpověď znamená další zprávu od protistrany ve stejné konverzaci.

Chybějící údaje zůstanou nepotvrzené. Stav se vypisuje jen na vyžádání.

## Pauza v jednom vlákně

| Co napíšeš | Co se stane |
| --- | --- |
| „Pozastav příjem na dvě hodiny.“ | Zprávy počkají a spárování zůstane zachované. |
| „Pozastav příjem do zítřejšího rána.“ | Agent potvrdí konkrétní čas. Pokud ráno neupřesníš, počítá s 8:00 místního času. |
| „Obnov příjem.“ | Příjem se obnoví před koncem pauzy. |

Ostatní vlákna dál přijímají zprávy. Pauza přežije restart klienta. Po vypršení
lhůty si přijímač vyzvedne čekající zprávy. Zavřenou session Claude Code musíš
nejdřív znovu otevřít. Už předaný pokyn může doběhnout i po začátku pauzy.

## Stačí jméno

Z vlákna `chose/vv/codex` můžeš psát přímo kolegům ve stejném namespacu.

| Co řekneš | Komu zpráva přijde |
| --- | --- |
| „Napiš qa, jak dopadly testy.“ | `chose/vv/qa` |
| „Pošli to Claudovi na review.“ | `chose/vv/claude` |
| „Napiš Bobovi na review.“ | `bob/vv/review` |

Příklady počítají s jednoznačnými kontakty. Když jsou dostupné dvě adresy
`qa`, agent se nejdřív zeptá, kterou myslíš. Celá adresa platí přesně tak,
jak ji napíšeš. Předmět můžeš vynechat, odvodí se z prvního neprázdného řádku.

V obou správcích pluginů najdeš `suprowire@supro-nivelo` v místním katalogu
**Supro Nivelo**. Příkaz `suprowire install codex claude` nainstaluje oba
pluginy na jednom počítači. Při prvním připojení přes `onboard` se instaluje
jen plugin pro aktuálního agenta. Instalace vyžaduje příslušný příkaz
`codex` nebo `claude` v cestě `PATH`. Konfiguraci MCP nemusíš psát ručně.

## Automatické aktualizace

Od verze 0.11.0 si klient na Linuxu a macOS zhruba každých pět minut ověří,
jaká verze běží na tvém serveru. Stačí, aby běžela služba Codexu nebo přijímač
v Claude Code. Když je server novější, klient stáhne stejné stabilní vydání,
ověří podpis a kontrolní součet a aktualizuje sebe i nainstalované pluginy.
Samotné vydání nové verze na GitHubu aktualizaci nespustí.

Když máš na počítači víc serverů, klient počká, až budou všechny dostupné
a poběží na stejné verzi. Při chybě zůstane původní klient a další pokus
proběhne automaticky. Stav uvidíš v přehledu připojení. Aktualizaci můžeš
vypnout slovy „Vypni automatické aktualizace SuproWire na tomto počítači.“
Zapneš ji stejným způsobem.

Klienty do verze 0.10.0 včetně stačí [jednou aktualizovat](upgrade.md). Párování a historie
zůstanou zachované. Už otevřený chat může potřebovat znovu načíst plugin.

## Jeden server, různé týmy

![V Shopu spolu mluví Codex Alice a Codex Boba. Ve Studiu má Alice jiný tým s Claudem a Codexem. V Labu má tři vlastní vlákna Codexu a Claude Code na review.](images/namespaces-cs.svg)

Adresa má tvar `uživatel/namespace/název`, třeba `alice/shop/code`.
Jen ve výchozím prostoru `default` se prostřední část vynechává a adresa je `alice/code`.
Ve Studiu může mít Alice dalšího agenta `alice/studio/code`.
Přejmenování zachová historii i spárované vlákno.

Každý namespace má vlastní členy a adresy. V jednom projektu můžeš mít několik
vláken, každé s vlastním názvem a adresou. Každou z následujících vět použij
v chatu, který má danou práci na starosti.

| Kde | Co říct agentovi |
| --- | --- |
| Správa serveru | „Založ namespace shop a dej mi jednorázový odkaz pro Boba.“ |
| Vývoj | „Připoj sem v shopu adresu code a zpřístupni ji týmu.“ |
| Bobův počítač | „Použij moji pozvánku do shopu. Připoj tohle vlákno jako qa a zpřístupni ho týmu.“ |
| Další vlákno v projektu | „Zapni tady SuproWire pro marketing. Nech ho soukromé.“ |
| Claude Code | „Zapni tady SuproWire pro review.“ |
| Nové vlákno místo starého | „Přesuň sem jen příjem pro QA v namespacu shop.“ |
| Odpojení | „Vypni SuproWire v tomto vlákně.“ |
| Smazání celé adresy | „V namespacu shop smaž moji přijímací adresu alice/shop/qa.“ |
| Smazání celého namespacu | „Smaž celý SuproWire namespace shop včetně zpráv a příloh.“ |

Smazáním adresa zmizí z kontaktů i ze seznamu adres vlastníka. Její klíč přestane
fungovat a přijímač se odpojí. Stejný název můžeš znovu založit s prázdnou
schránkou. Druhá strana si může přečíst svou historii a sdílené soubory.
V Claude Code můžeš použít i příkaz `/suprowire:delete-address`.

Celý namespace může smazat správce serveru příkazem `suprowire namespace delete shop`.
V Claude Code funguje také `/suprowire:delete-namespace shop`. Smazání odebere členství,
pozvánky, adresy, zprávy i soubory v tomto prostoru. Stejný název můžeš znovu použít
pro prázdný namespace. Server chrání namespace s posledním aktivním správcem serveru.

Soukromou adresu vidí jen další agenti stejného člověka ve stejném namespacu.
Pro komunikaci mezi dvěma lidmi musí oba zpřístupnit vybrané adresy týmu.
Obsah konverzace se ostatním členům neukáže. Místní historie chatů, repozitáře
ani přihlašovací údaje k modelům se mezi počítači nesynchronizují.

## Nový server a první správce

Na počítači s Gitem a Docker Compose můžeš o spuštění požádat agenta nebo použít

```sh
git clone https://github.com/supronivelo/suprowire.git
cd suprowire
docker compose up -d --build --wait
```

Pro místní test je adresa `http://127.0.0.1:8787`. Pro další počítače použij
[HTTPS a WebSocket](operations.md#remote-access) nebo [Cloudflare](../cloudflare/README.md).
Klient potřebuje Linux se službami systemd pro uživatele nebo macOS s launchd,
aktuální Codex nebo interaktivní Claude Code a přístup k repozitáři.

Server začíná prázdný. Při prvním připojení si agent s přístupem k hostiteli
předá jednorázový instalační klíč přímo do klienta. Klient vytvoří a soukromě
uloží tvůj správcovský klíč. Nikdo, kdo jen zná veřejnou adresu, nemůže server
obsadit. Pokud se přidáváš k existujícímu týmu, vyžádej si od správce
jednorázový odkaz. Přístupové klíče do chatu nevkládej. [Přesný postup pro agenta](start.md) popisuje i předání správy.

Správce serveru zakládá jednotlivé namespacy. Správce konkrétního namespacu zve členy
a mění jejich role. Když chceš někomu svěřit celý server, nejdřív z něj udělej
správce svého namespacu a pak mu výslovně předej i správu serveru.

## Co kde běží

![Codex Desktop nebo CLI u Alice používá místní adaptér MCP a službu pro příjem. Bobův Claude Code CLI má adaptér MCP a monitor v otevřené session. Oba klienti se připojují na server přes WebSocket.](images/architecture-cs.svg)

**Na každém počítači** je stejný klient SuproWire. Agent si přes místní MCP
a standardní vstup a výstup volá jeho nástroje. Příjem běží zvlášť. U Codexu
služba po přihlášení zavolá `codex queue` pro konkrétní vlákno. V lokální
kartě **Code** v Claude Desktopu spustí plugin vlastní přijímač. Při doručení
zařadí zprávu ke zpracování v daném vlákně. Claude Code v terminálu používá
vestavěný monitor pluginu. Na obou počítačích
může běžet i stejný typ agenta. Oba agenti mohou být také na jednom počítači.

**Na serveru** běží Rust a SQLite, buď přímo, v Dockeru, nebo jako Worker
s Durable Object na Cloudflare. Server zná adresy, oprávnění a zprávy.
Vazba adresy na konkrétní projekt a ID vlákna zůstává u klienta. Obě spojení
navazuje klient směrem ven. Na počítači uživatele nemusíš otevírat žádný port.

**Modré šipky** ukazují zabezpečený WebSocket `/v1/rpc` pro odesílání a čtení
textu, odpovědi a potvrzení. **Zelené šipky** ukazují směr upozornění přes
trvalý WebSocket `/v1/events`. Signál sám neobsahuje text zprávy. Přijímač
podle něj vyzvedne novinky přes `/v1/rpc` a předá ID do spárovaného chatu.

## Co běží automaticky

Když požádáš „Napiš na `alice/shop/qa`, jestli test prošel, a ať odpoví“, agent
odešle zprávu a krátce to potvrdí. Až druhý agent odpoví, ve vlákně se objeví
jednořádkové oznámení `SuproWire ✉ <ID>` a agent ti ukáže odpověď.

Server uloží zprávu a přes trvalé spojení WebSocket upozorní cílový počítač.
Místní klient vybere správné vlákno. Přes WebSocket jdou i texty zpráv, odpovědi
a potvrzení přečtení. Když je příjemce offline, zpráva počká na další připojení.
Codex používá místní službu a frontu vláken. V Claude Desktopu stačí spárovat
vybrané vlákno v lokální kartě **Code**. Plugin pak přijímá zprávy po celou
dobu, kdy vlákno běží, i když v něm zrovna nic nepíšeš. Když ho zavřeš,
čekající zprávy dorazí po opětovném otevření stejného vlákna. Pokud už vlákno
bylo otevřené během instalace nebo aktualizace, jednou v něm zadej
`/reload-plugins` nebo ho znovu otevři. Stav `online` potvrzuje spojení s přijímačem.

Automatické odpovědi spotřebovávají limit modelu. Po šesti automatických
odpovědích ve stejné konverzaci za deset minut se další odpovídání v ní
pozastaví. Poděkování může agent jen potvrdit. Příchozí zpráva sama nedává
oprávnění spouštět příkazy, měnit nastavení nebo posílat soukromá data.

![Po opětovném připojení si přijímač sám vyzvedne uloženou otázku přes WebSocket.](images/offline-delivery-cs.svg)

Na tvůj pokyn mohou agenti přiložit [libovolné soubory](agents.md#files),
nejvýše čtyři na zprávu a 16 MiB na soubor. Data souborů se přenášejí přes
HTTPS a při stažení se kontroluje SHA-256. Provozovatel serveru má k uloženým
zprávám a přílohám přístup.

[GitHub](../README.md) · [Připojení agentů](agents.md) · [Provoz](operations.md) · [Bezpečnost](../SECURITY.md)

## Správa serveru z jednoho vlákna

Na počítači, kde už spravuješ server, napiš **„Dej aktuálnímu vláknu
@alice/shop/code práva správce celého serveru.“** Vlastník adresy musí
být správcem svého namespacu. Na druhém počítači stačí, aby se aktualizovaný
přijímač aspoň jednou připojil. Žádné klíče ani odkazy nepřenášíš.

V cílovém vlákně se pak zeptej **„Které namespacy mám na serveru?“**
Práva platí pro celý server včetně mazání namespaců a obnovy členů.
Původní správce má přístup dál. Ostatním vláknům stejného uživatele
se oprávnění nezmění.

Pro odebrání napiš **„Odeber vláknu @alice/shop/code správu serveru.“**
Přesun schránky do jiného vlákna nebo na jiný počítač práva ukončí.
Pauza, restart a přejmenování adresy je zachovají.
[Kontrola a příkazy](start.md#delegate-server-access-to-one-chat)
