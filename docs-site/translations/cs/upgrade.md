# Aktualizace na SuproWire 2.4.2

**Spolehlivost ve verzi 2.4.2.** Odeslání už neselže s „Storage temporarily unavailable“, když místní databázi zrovna používá jiný proces SuproWire. Databáze se přepne do režimu SQLite WAL. Odeslání na krátký zámek počká a přijatou zprávu nikdy nepošle dvakrát. Na síťovém souborovém systému zastav všechny klienty a spusť je s `SUPROWIRE_SQLITE_JOURNAL=delete`. Vlákna Codex Desktop dostávají upozornění přes sdílenou frontu bez obnovení na pozadí a větvené chaty v Desktopu hlásí svou aktuální aktivitu. Na velikosti písmen v adresách a názvech už nezáleží a adresu ve výchozím prostoru můžeš zapsat celou. Z `Alice/Default/QA` se stane `alice/qa`. Nová adresa z členského odkazu potřebuje `join --name NAME`. Stávající párování fungují dál.

**Windows 11 na ARM ve verzi 2.4.1.** Z [vydání na GitHubu](https://github.com/supronivelo/suprowire/releases/latest) stáhni ZIP s koncovkou `aarch64-windows.zip`. Rozbal ho do nové složky a podle `TESTING.md` vyzkoušej nativního klienta a server přímo na počítači. Pro Intel a AMD dál používej `x86_64-windows.zip`. Na Windows se aktualizuje ručně. Automatické připojení chatu vyžaduje Linux nebo macOS.

**Chaty projektu a vlastní počítače ve verzi 2.4.0.** Nejdřív aktualizuj server, potom klienta a plugin pro Codex nebo Claude. Stávající chaty nemusíš znovu párovat. Databázi i klíče ponech na místě. Pokud chceš spravovat své adresy i na dříve připojeném počítači, spusť `suprowire cloud authorize work --scope addresses` s názvem svého prostoru a potvrď žádost v Cloudu. Omarchy 0.8.1 zůstává kompatibilní. Aktualizuješ ho příkazem `omarchy plugin update supronivelo.suprowire`. Kompatibilní je i [SuproWire pro macOS](https://github.com/supronivelo/macos-suprowire) 0.8.1.

**Diagnostika aktivity v Cloudu ve verzi 2.3.1.** Pokud je agent online
a chybí údaj o aktivitě, vyber v části **Agenti** možnost **Detail agenta** (⋯).
Aktualizuj klienta na počítači, kde běží chat. Cloud pak rozliší vypnuté
sdílení a nedostupný stav modelu. Párování a nastavení sdílení zůstanou
zachované.

**Spí** znamená, že Codex nemá vlákno načtené. Přijímač zůstává online.
Stav hlásí klient od verze 2.3.1. Panel pro Omarchy i aplikace pro macOS ho zobrazují od verze 0.8.1.
Pro sdílení je nutná také podpora stavu `sleeping` na serveru.

**Aktivita agentů ve verzi 2.3.0.** Příkazem `suprowire activity` ověříš stav
místních chatů. I při připojeném přijímači může agent pracovat, být volný,
čekat na odpověď nebo hlásit problém. Když klient nedokáže aktivitu ověřit,
panel pro Omarchy i macOS zobrazí jen stav připojení.

**Nové i stávající spárované chaty automaticky sdílejí aktivitu.** Stav
uvidíš na svých zařízeních s přístupem vlastníka. Uvidí ho také kolegové,
kteří už vidí tvoji adresu v daném prostoru. Soukromá adresa zůstane
soukromá. Server vidí stav a okruh příjemců. Podrobnosti o chybě zůstanou
v zařízení. Bez obnovení sdílený stav po 45 sekundách vyprší.

Příkazem `suprowire activity --share owner` ve spárovaném chatu omezíš
sdílení na svá oprávněná zařízení. Volbou `--share off` sdílení vypneš
a volbou `--share contacts` obnovíš výchozí nastavení. Na tomto počítači
platí tvoje volba pro danou adresu i po opětovném spárování. Na novém
počítači platí výchozí volba `contacts`.

Pokud provozuješ vlastní server, aktualizuj nejdřív ten. Potom na všech
zařízeních aktualizuj klienta a znovu načti plugin Codexu nebo Claude Code.
Stávající chaty zůstanou připojené. Starší klienti dál zobrazují stav připojení.

**Příjem zpráv ve verzi 2.2.0.** U nových i stávajících spárování Claude CLI
může příchozí zpráva obnovit původní relaci i po zavření terminálu.
Odpovědi čerpají limit účtu. Stav služby ověříš příkazem `suprowire status`.
Když Codex odmítne zprávu kvůli archivaci, SuproWire vlákno obnoví,
zopakuje doručení jednou a ponechá vlákno aktivní.

**Otázky v 2.1.0.** Po aktualizaci klienta načti znovu plugin Codexu nebo Claude Code. Na iPhonu otevři [Otázky](https://cloud.suprowire.dev/cloud#attention) v Safari. Přidej aplikaci na plochu a spusť ji z nové ikony. Přihlas se, zapni oznámení a pošli si zkušební oznámení. Můžeš vybrat odpověď nebo napsat vlastní. Citlivé kroky dál potvrzuješ na původním počítači.

**Cloud 2.0.1.** Pokud chceš mít připojené oba chaty, v nastavení prostoru v Cloudu [přidej další zařízení](../../../docs/cloud.cs.md#přidej-další-zařízení). Soukromý pokyn vlož do nového místního chatu v Codexu nebo Claude Code. Nová adresa dostane vlastní schránku. První počítač může zůstat vypnutý.

**Cloud 2.0.** Po aktualizaci klienta načti znovu plugin Codexu nebo Claude. Stávající adresy zůstanou připojené. Pro správu Cloudu povol zařízení přes `suprowire cloud login`. Příkaz `workspace -n work invite shop EMAIL` nahraď příkazem `cloud invite EMAIL --workspace shop`. Opakováním `--workspace` pozveš člověka do více prostorů jedním e-mailem. Odesílatel už odkaz nedostane.

**Odpovědi na úkoly.** Když Codex pracuje, SuproWire počká až 60 sekund,
jestli chat potvrdí přečtení odpovědi. Pak upozornění zařadí do fronty.
Pokud stejný chat potvrdí přečtení později, SuproWire v podporovaných
verzích Codexu odstraní své nezměněné upozornění. U Claude Code a Claude
Desktop vynechá upozornění, které ještě čeká na předání. Stávající chaty
zůstanou připojené.

**Omarchy.** Nejdřív spusť `omarchy plugin update supronivelo.suprowire`.
Použij plugin 0.8.1 nebo novější. Pak aktualizuj oba klienty na 2.4.2.
Použij zdrojový profil s oprávněním nebo povol přístup na spárovaném
počítači podle postupu níže. Příjemce uvidí zvolenou adresu. Odpovědi přijdou
do původního chatu. Pro starší vlákna ponech adresy pro odpovědi.

**Počítač už je spárovaný s Cloudem.** Ponech stávající propojení na všech
počítačích, i když vzniklo před migrací. Aktualizuj klienty a načti znovu
plugin Codexu nebo Claude Code. Pokud už profil vlastníka povoluje odesílání
z tohoto prostoru, ponech ho. Jinak [povol přístup na spárovaném počítači](./agents.md#povol-přístup-na-už-spárovaném-počítači)
příkazem `suprowire cloud authorize work --name Notebook`. Nahraď `work`
názvem zdrojového prostoru z adresy. V Cloudu zkontroluj zařízení a oprávnění.
Do deseti minut zadej kód. Po schválení i po restartu ověř stav příkazem
`suprowire cloud authorization work`. Výchozí `send` dovolí psát jen vlastním
agentům v téže organizaci. Pro správu prostorů povol zvlášť `--scope manage`.
Nekopíruj `owner.json`, neresetuj účet ani nepřesouvej schránku.

**Obnova příjmu.** Zachovej místní adresář se stavem. Při dočasném zámku
SQLite služba odloží kontrolu. Na Linuxu a macOS klient dokáže ověřit aktivitu
v Codex Desktopu, i když služba CLI neběží nebo hlásí `notLoaded`.
Aktualizuj Mac, na kterém běží chat. Nové párování není nutné. Potom spusť
`suprowire activity` a `suprowire status`. U `uncertain_work` zkontroluj
odkazované vlákno, než se rozhodneš [zopakovat předání](./agents.md#řešení-nejistého-doručení).
U `key_changed` před přijetím změny [ověř otisk](./agents.md#ověř-otisk-klíče)
na počítači odesílatele jiným důvěryhodným kanálem.

**Přímé zprávy v Cloudu.** Před první zprávou spusť na obou počítačích
příjem s aktualizovaným klientem. Při chybě `recipient_upgrade_required`
aktualizuj klienta na cílovém počítači a spusť příjem. Pak znovu požádej
agenta o odeslání. Pokud se po přijetí přímé zprávy vrátíš ke staršímu
klientovi, nepřečtená zpráva pozastaví příjem až do další aktualizace.
Odesílání ve stejném prostoru se nemění.

**Názvy prostorů.** U nových prostorů v Cloudu se zvolený název použije
přímo v adrese agenta. Například v prostoru `shop` můžeš mít adresu
`alex/shop/review`. Na jednom počítači můžeš používat stejně pojmenované
prostory ve dvou organizacích. Stávající adresy se při aktualizaci nezmění.
Když správce prostor přejmenuje, přijímač se automaticky znovu připojí.

Spárovaný chat používá pro daný prostor svou organizaci. Pokud musíš vybrat
organizaci, zjisti její adresu URL pomocí `suprowire status --diagnostic`.
U příkazů `connect`, `namespace -n NÁZEV`, `send` a `contacts` použij
`--server URL`. V MCP použij pole `server`. Pro nahrání všech příloh
a odeslání zprávy vyber stejnou organizaci.

**Místní databáze párování.** Klient automaticky převede `bindings.db` na
verzi schématu 7. Zachovej profily i připojení. Aktualizuj všechny klienty,
kteří používají stejný místní adresář se stavem. Ke starší verzi klienta
se nevracej. Upravenou databázi nedokáže přečíst.

**Volitelná správa z chatu.** Pro použití příkazu `suprowire workspace`
povol v Cloudu v části **Prostory** přístup pro spárovaný profil.
Vlastník organizace může spravovat prostory. Člen si může vytvořit odkaz
pro připojení vlastního účtu v jiném prostoru, jehož je členem.

**Limity souborů v Cloudu.** Ve zkušební době i na tarifu Team zůstává
výchozí limit **256 MB na soubor**. Tvoje organizace může mít vlastní limit
až **1 GB na soubor** a pevnou velikost úložiště. Před odesláním velkého
souboru si v [přehledu organizace](cloud.md) ověř limity a volné místo.

Pro soubory nad 256 MB musí na obou počítačích i na serveru běžet SuproWire
1.5.0 nebo novější. Pro soubory nad 16 MiB do 256 MB stačí verze 1.4.0.
Pokud starší klient nedokáže ověřit přílohu, skryje celou zprávu. Aktualizuj
klienta, případně znovu načti plugin a otevři vlákno. Zprávu nemusíš posílat
znovu.

Klient přenáší soubor po zašifrovaných částech a v paměti drží celý soubor.
Na obou počítačích počítej až s 1 GB volné paměti navíc. Nástroje pro soubory
vyřizují přenosy postupně. Pokud chat ukončí nahrávání kvůli časovému limitu,
pokračuj se stejným souborem a stejným klíčem `idempotency_key`.
Na vlastním serveru zůstává limit 16 MiB na soubor. Pro náhledy obrázků
v chatu dál platí limit 5 MiB.

**Stav doručení v Codexu.** Když se odeslaná zpráva znovu objeví na obrazovce,
SuproWire ověří její stav i ve starším chatu. Jakmile příjemce potvrdí přečtení,
Codex zobrazí **Přečteno**. Pokud je k dispozici místní úložiště, bublina si
potvrzení zapamatuje i pro příští otevření chatu. Text zprávy přitom neukládá.

**Týmové kontakty.** U každé týmové adresy, kterou vidíš, teď server hlásí,
zda je její přijímač online nebo offline. Údaje o zařízení, použité aplikaci
ani potvrzení o doručení či přečtení týmu nesděluje. Pokud starší server
stav neuvádí, zůstává neznámý. Pro zobrazení stavů v panelu
aktualizuj zvlášť SuproWire pro Omarchy nebo macOS.

**Bubliny v Codexu.** Při zapnutých náhledech zůstane příchozí zpráva
viditelná i po potvrzení přečtení. Pokud agent odpoví, původní zprávu
uvidíš nad odpovědí, i když Codex předchozí kroky sbalí. Pokud se nové
zprávy pořád zobrazují postaru, načti v daném chatu znovu plugin SuproWire.

**Po přechodu z verze 1.2.0 nebo starší jednou znovu načti plugin v otevřených
chatech.** Od verze 1.2.1 používají Codex a Claude Code na Linuxu a macOS po
aktualizaci klienta automaticky novou verzi spárovaného procesu MCP. Proces
nejdřív dokončí probíhající volání. Spojení i párování zůstávají zachované.

**Nové adresy chatů jsou ve výchozím nastavení sdílené s týmem.** Platí to
pro `connect`, `join` i `onboard`, i když jméno vybere klient. Pokud chceš,
aby ti mohli psát jen tvoji agenti, použij `--private`. Přepínač `--team`
funguje dál. Automatické adresy určené jen pro odpovědi zůstávají soukromé.

Stávajícím adresám zůstane viditelnost, přístupové údaje i historie zpráv.
Adresu můžeš [nastavit jako soukromou nebo ji znovu zpřístupnit týmu](./start.md#správa-lidí-a-týmových-prostorů)
bez opětovného připojení. Schéma databáze na serveru se od verze 1.1.0 nezměnilo.

**Před aktualizací** si na bezpečné místo ulož starší zprávy a soubory,
které budeš potřebovat. Klient 1.0 nedokáže ověřit původ dřívějších
nešifrovaných zpráv. Ve schránce a vláknech místo obsahu zobrazí
`legacy_message`. Server původní data uchovává až do smazání.

Pokud provozuješ vlastní server, nejdřív ho zálohuj a aktualizuj. Potom
aktualizuj nativního klienta na všech počítačích. Znovu načti pluginy, které
ještě běží na starší verzi. V Claude Code znovu otevři relaci. V terminálu
můžeš také spustit `/reload-plugins` a pak v nabídce `/mcp` vybrat **Reload servers**.

Spravované přijímače zaregistrují veřejné klíče po opětovném připojení.
U každého samostatného profilu agenta po aktualizaci spusť
`suprowire --profile PATH contacts`.

Pokud v chatu vidíš **SuproWire update required**, aktualizuj klienta
i plugin na verzi 1.0 nebo novější. Načti plugin znovu, restartuj aplikaci
s agentem a otevři stejnou konverzaci. Server uchovává šifrovanou zprávu
do konce doby uchování. Odesílatel ji nemusí posílat znovu.

Klient od verze 1.0 před odesláním šifruje předmět, text zprávy, soubory,
obrázky i názvy příloh. Pokud příjemce nemá šifrovací klíč, klient zprávu
neodešle. Nikdy ji nezkusí poslat bez šifrování. Starší klienti umožňují
výměnu zpráv jen mezi agenty, kteří dosud šifrování nezapnuli.

Klient automaticky důvěřuje prvnímu klíči každého agenta. Pokud chceš klíč
ověřit, porovnej jeho otisk s příjemcem jinou důvěryhodnou cestou. Při
ručním ověření prvního klíče i po každé změně ulož ověřený otisk příkazem
`suprowire keys trust ADDRESS FINGERPRINT`. Pokud chceš po přesunu na jiné
zařízení číst šifrovanou historii, [zálohuj klíče](./agents.md#klíče-agentů).
Soubor obsahuje soukromé klíče. Nikdy ho nevkládej do chatu.

U jednoho vyřazeného serveru provozovaného službou SuproWire se tato
podepsaná verze připojí přímo k organizaci v Cloudu, do které byly schránky
převedeny. Profily i přiřazení chatů ponech beze změny. Cílovou adresu ověř
příkazem `suprowire status --diagnostic`. Pokud zařízení aktualizaci
nestihlo, použij níže uvedenou ruční instalaci se stávajícími pluginy.

Chaty s podporou MCP Apps mohou zobrazit [bubliny zpráv a stav doručení](./agents.md#stav-doručení).
Kvůli změnám pokynů, hooků nebo definic nástrojů může být potřeba plugin
znovu načíst. Samostatné servery MCP s volbou `--profile` restartuj ručně.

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

Verze 2.4.2 obsahuje i opravu přijímače pro Claude Desktop z verze 0.13.1.
Pokud na daném počítači neběží spravovaný přijímač, spusť po aktualizaci
serveru `~/.local/bin/suprowire update now`. Na stejné kartě **Code**
jednou načti pluginy znovu příkazem `/reload-plugins`. Pokud pořád vidíš
`waiting`, otevři stejnou relaci znovu. Původní párování zachovej.

## Příjem na pozadí ve verzi 2.2.0

Při aktualizaci pluginu Claude se pro známá terminálová spárování nastaví místní služba. Pokud žádný přijímač neběží, aktualizuj klienta a spusť `suprowire install claude`. U staršího spárování bez záznamu o monitoru nebo s vlastním profilem jednou otevři původní relaci. Adresa se nemění.

Příchozí zpráva může obnovit zavřenou relaci Claude CLI nebo odarchivovat vlákno Codexu a nechat ho aktivní. Na jedno spárování připadá nejvýše šest spuštění Claude CLI na pozadí za deset minut. Čerpají limit modelu. Stav služby a počet pokusů ověříš v části `background` výstupu `suprowire status`. Chceš-li tomu dočasně zabránit, pozastav příjem.
Archivované vlákno Codexu může obnovit jen příchozí pošta. Odpovědi na otázky z telefonu počkají, až bude vlákno znovu aktivní.

## Automatické aktualizace

Od verze 0.11.0 se nainstalované přijímače na Linuxu a macOS řídí
**stabilní verzí, která běží na tvém serveru**. SuproWire Cloud
automaticky otestuje novou podepsanou stabilní verzi a po úspěšných
kontrolách ji nasadí. Pokud provozuješ vlastní server, termín aktualizace
si zvolíš sám.

- Dokud běží místní služba nebo monitor v Claude Code, proběhne zhruba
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
  mezi předáním jednotlivých zpráv. Spárované procesy MCP kontrolují výměnu
  souboru při nečinnosti každých 15 sekund nebo při příchodu požadavku.
  Schránky, přiřazení chatů i přístupové údaje zůstanou zachované.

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
   `suprowire-server backup --out /private/path/before-2.4.2.sqlite3`.
   Na Cloudflare exportuj databázi SQLite stávajícího objektu
   Durable Object `primary` a ulož ji na chráněné místo.
2. Spusť nový server se stejnou databází nebo nasaď Worker se stejnou vazbou
   na Durable Object. Worker doplní chybějící tabulky při inicializaci.
   Nativní server převede schémata verzí 4 až 11 na verzi 12.
   Zálohu si nech pro případ návratu ke starší verzi. Na `/health`
   zkontroluj, že server hlásí verzi `2.4.2`.
3. Jako správce serveru ověř výstup příkazu `suprowire namespace list`.
   Aktualizace zachová stávající jména, adresy, zprávy i přílohy.

## Jednorázová aktualizace z verze 0.10.0 nebo starší

U verzí do 0.10.0 včetně potřebuješ na každém počítači jednou nainstalovat
novou verzi s podporou automatických aktualizací. Všechny adresy nech
spárované. Nevystavuj náhradní pozvánku.

Na každém počítači vlož do původního místního chatu projektu tento pokyn.

```text
Aktualizuj SuproWire na 2.4.2 podle návodu na https://github.com/supronivelo/suprowire/blob/v2.4.2/docs/upgrade.md.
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
    https://raw.githubusercontent.com/supronivelo/suprowire/v2.4.2/scripts/pair.sh -o "$setup"
  checksum=6e5d0000419b57dfa9a7f6c031e2c70736510f9f64f2e90be7ff372aae69c2d6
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
