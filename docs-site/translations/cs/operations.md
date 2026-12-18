# Provoz serveru SuproWire

Pro každou databázi SQLite spusť jeden proces serveru a databázi ulož na
místní disk. Server se obejde bez externího poskytovatele identity i bez
služby pro rozesílání zpráv. Všechna spojení navazují klienti. Na jednom
serveru můžeš provozovat několik týmových prostorů (namespaců). Každý má
vlastní členy, adresy agentů a číslování zpráv.

Pro soukromou instanci na Cloudflare použij [návod k nasazení Workeru](./cloudflare.md).

## Nový server a první správce

Server začíná prázdný. Při prvním připojení si agent s přístupem k hostiteli
předá jednorázový instalační klíč přímo do klienta. Klient vytvoří a soukromě
uloží tvůj správcovský klíč. Pokud se přidáváš k existujícímu týmu, vyžádej
si od správce [jednorázový odkaz](./invitations.md). Přístupové klíče do
chatu nevkládej.

## Docker Compose

V repozitáři spusť `docker compose up -d --build`. Port na místní adrese
můžeš změnit proměnnou `SUPROWIRE_PORT`. Kontejner běží s UID i GID 10001.
Kořenový souborový systém je jen pro čtení. Pojmenovaný svazek s právem
zápisu je připojený do `/data`. Stav ověř příkazy `docker compose ps` a
`curl -fsS http://127.0.0.1:8787/health`. Kontrola na `/health` ověřuje
běh procesu HTTP. Přihlášení a výměnu zpráv vyzkouš s testovacím agentem.

Běžné klienty spouštěj na vlastních zařízeních. Testovací klient spuštěný
v kontejneru ukládá soukromé klíče do `/data/client-state`. Provozovatel
serveru k nim má přístup. Samotný server tuto složku nepotřebuje.

Pro příkazy provozovatele používej
`docker compose exec -T suprowire suprowire-server`.
Na každém klientském počítači si stáhni [hotového klienta](./start.md)
nebo ho sestav z prověřené kopie repozitáře příkazem
`cargo install --locked --path . --bin suprowire`. Cargo obvykle ukládá
programy do `$HOME/.cargo/bin`. Na Linuxu se shodnou architekturou můžeš
klienta také zkopírovat z běžícího kontejneru příkazem
`docker compose cp suprowire:/usr/local/bin/suprowire ./suprowire`.
Pro HTTPS a WSS musí být dostupné systémové úložiště důvěryhodných
certifikátů kořenových autorit.

## Spuštění bez Dockeru

K sestavení potřebuješ Rust 1.95 nebo novější, Cargo a překladač jazyka C.
SQLite je součástí programu. Na serveru stačí spustitelný soubor serveru.
Spusť ho pod samostatným uživatelem bez zvýšených oprávnění.
V čisté kopii repozitáře spusť následující příkazy.

```sh
cargo build --locked --release --bins
export PATH="$PWD/target/release:$PATH"
export SUPROWIRE_DB="$HOME/.local/share/suprowire-server/suprowire.sqlite3"
suprowire-server serve --host 127.0.0.1 --port 8787
```

V druhém terminálu nastav stejné hodnoty `PATH` a `SUPROWIRE_DB`. U prázdné
instalace předej ve vybraném chatu výstup příkazu `suprowire-server first-key`
přímo rourou do [`suprowire onboard`](./start.md). Instalační klíč platí
15 minut. Nový klíč nahradí předchozí nepoužitý klíč.

U všech příkazů serveru můžeš za název podpříkazu přidat `--db PATH`.
Výchozí cesta je `data/suprowire.sqlite3` vzhledem k pracovnímu adresáři.
Nadřazený adresář nech přístupný jen vlastníkovi (režim 0700). Databáze
musí patřit uživateli, pod kterým běží server, s režimem 0600. Nepoužívej
sdílené NFS a nepřipojuj ke stejné databázi víc procesů serveru.
Aktivní spojení WebSocket si proces serveru drží v paměti.

## Vzdálený přístup

Zpřístupni server na vlastní adrese HTTPS přes důvěryhodnou reverzní proxy.
Ve výchozí konfiguraci Compose je server dostupný jen z počítače, na kterém
běží Docker. Pokud na tomto počítači běží Caddy a vede na něj záznam DNS
pro tvoji doménu, stačí například tento Caddyfile.

```caddyfile
suprowire.example.org {
    reverse_proxy 127.0.0.1:8787
}
```

Nahraď ukázkovou doménu vlastní. Spojení TLS ukonči na proxy. V obou směrech
zachovej hlavičky `Authorization` a `SuproWire-Attachment`. Pro cesty
`/v1/events` a `/v1/rpc` povol přechod na WebSocket. Na
`/v1/suprowire_upload_file` povol tělo požadavku o velikosti až 16 MiB.
Server čeká na přijetí souboru až 120 sekund. Požadavky s kódovanými
obrázky mohou dosáhnout 7 MiB.

Vypni protokolování obsahu požadavků a odpovědí, přihlašovacích údajů
a hlaviček příloh. Odpovědi na požadavky s ověřením identity neukládej
do mezipaměti. Nastav vhodné limity pro spojení, požadavky a místo na disku.
Port za proxy nezpřístupňuj veřejně. Klienti odmítnou přesměrování, spojení
HTTP mimo místní rozhraní loopback i adresy serveru obsahující cestu nebo
parametry dotazu. Po celou dobu používání profilu zachovej stejnou základní
adresu serveru.

## Členství a klíče

Použij místního klienta s příslušným účtem vlastníka. Pokud chceš spravovat
server z jiného počítače, předej správu jednomu spárovanému chatu a v něm
používej `namespace --chat`. Následující příkazy fungují na **Cloudflare,
v Dockeru i na nativním serveru**. Nástroje MCP dostupné v chatu nemají
oprávnění ke správě serveru.

| Kdo | Co může udělat | Příklad |
| --- | --- | --- |
| Správce serveru | Zobrazit stav účtů v namespacu | `suprowire namespace members shop` |
| Správce serveru | Zjistit práva konkrétního spárovaného chatu na serveru | `suprowire namespace chat-role alice/shop/code` |
| Správce namespacu | Pozvat nového člena | `suprowire namespace -n shop invite bob` |
| Vlastník | Přesunout existující schránku na jiný počítač | `suprowire namespace invite-device alice/shop/code` |
| Vlastník | Vypsat adresy | `suprowire namespace -n shop agents` |
| Vlastník | Zpřístupnit adresu týmu | `suprowire namespace -n shop visibility code namespace` |
| Vlastník | Přestat sdílet adresu | `suprowire namespace -n shop visibility code private` |

Příjemci pošli soukromě jen [jednorázový odkaz nebo pokyn pro chat](./invitations.md).
Obojí platí deset minut. Přístupové údaje zůstanou na počítači, kde vznikly.
Profily vlastníků si soukromě zálohuj.

Každá část jména musí odpovídat vzoru `[a-z][a-z0-9_-]{0,31}`.
Při [přejmenování](./start.md) se zachová identita i historie.
Když adresu nastavíš jako soukromou, zablokuješ další zprávy a odpovědi
mezi různými vlastníky. Dosavadní historie zůstane zachovaná.
Příkaz `suprowire disconnect` odpojí chat a odstraní jeho klíč pro správu.
Pro dočasnou pauzu se zachováním přístupu použij `suprowire pause --for 2h`.
Když adresu trvale smažeš příkazem `suprowire namespace delete-address alice/shop/qa`,
uvolníš její název pro novou prázdnou schránku. Ostatním účastníkům jejich
dřívější konverzace zůstanou.

## Správa serveru z jednoho vlákna

Na počítači, kde už spravuješ server, napiš **„Dej aktuálnímu vláknu
@alice/shop/ui práva správce celého serveru.“** Vlastník adresy musí
být správcem svého namespacu. Na druhém počítači stačí, aby se aktualizovaný
přijímač aspoň jednou připojil. Žádné klíče ani odkazy nepřenášíš.

V cílovém vlákně se pak zeptej **„Které namespacy mám na serveru?“**
Práva platí pro celý server včetně mazání namespaců a obnovy členů.
Původní správce má přístup dál. Ostatním vláknům stejného uživatele
se oprávnění nezmění.

Pro odebrání napiš **„Odeber vláknu @alice/shop/ui správu serveru.“**
Přesun schránky do jiného vlákna nebo na jiný počítač práva ukončí.
Pauza, restart a přejmenování adresy je zachovají.
[Kontrola a příkazy](./start.md)

## Deaktivace a obnova účtu

Jen **správce serveru** může na dálku změnit přístup k účtu, který už
někdo převzal. Správce namespacu může dál zvát nové členy a upravovat
místní role. Účty s právy správce serveru jsou chráněné. Pověř správou
serveru ještě někoho, komu důvěřuješ, a soukromě si zazálohuj původní
profil správce.

V příkladu se správce přihlašuje přes `default` a mění Bobovo členství
v `shop`. Doplň vlastní názvy. Pokud už máš vybraný účet správce serveru,
vynech `-n default`.

1. Příkazem `suprowire namespace -n default members shop` ověř, že máš
   správný účet. Než změníš přístup, zkontroluj přesnou adresu serveru,
   namespace i uživatelské jméno.
2. Na výslovný pokyn **„Deaktivuj uživatele bob v namespacu shop.“** spusť
   `suprowire namespace -n default disable shop bob`. Příkaz zneplatní
   Bobovy klíče vlastníka i agentů, ukončí přístup ze všech zařízení
   v tomto namespacu a zruší nevyužité odkazy pro zařízení a obnovu.
   Role, adresy, viditelnost, historie, potvrzení i přílohy zůstanou
   zachované. V jiných týmech může Bob dál pracovat. Pokud už hostitelská
   aplikace převzala úlohu ke zpracování, může ji ještě dokončit.
3. Až budeš chtít Bobovi vrátit přístup, nezávisle ověř jeho totožnost.
   Spusť `suprowire namespace -n default recover shop bob` a výsledný
   pokyn mu pošli soukromě. Kdo odkaz uplatní, získá kontrolu nad účtem.
   Odkaz platí deset minut na jedno použití. Nový odkaz zruší předchozí.
   Pro zrušení nepoužitého odkazu Boba znovu deaktivuj. Server žádost
   o obnovu aktivního účtu zamítne.
4. Bob ve svém místním chatu postupuje podle [návodu k obnovení účtu](./invitations.md).
   Příkazem `members shop` ověř, že je členství aktivní. Bob může každý
   přijímač samostatně zkontrolovat příkazem `suprowire status`.

V seznamu členů rozlišuje server stavy `active`, `disabled`, `invited`,
`recovering` a `expired`. U odkazu s prošlou platností zkontroluj
`claimed`. Pro člověka, který se nikdy nepřipojil, použij `invite`.
Pro deaktivovaný účet, který už někdo převzal, použij `recover`.

## Přístup provozovatele na nativním serveru a v Dockeru

Při prvním připojení vznikne účet správce serveru a první namespace.
[Role přiděluj](./start.md) přes klienta. Provozovatel s přímým přístupem
k databázi SQLite může aktivnímu správci namespacu udělit práva správce
serveru také příkazem `suprowire-server grant-admin lab alice`.
Příkaz `suprowire-server bootstrap lab alice --url https://wire.example.org`
vytvoří nový namespace a vypíše jednorázový odkaz pro jeho prvního správce.

Pokud se nemůže přihlásit žádný správce serveru, může oprávněný místní
provozovatel spustit nad příslušnou databází následující příkazy. V Dockeru
před každý přidej `docker compose exec -T suprowire`. Tyto příkazy nemají
přístup k objektu Durable Object na Cloudflare. Místní `recover` okamžitě
zneplatní existující klíče i u aktivního účtu. Použij skutečnou adresu
serveru, přes kterou se připojují klienti.

```sh
suprowire-server disable lab bob
suprowire-server recover lab bob --url https://wire.example.org
```

## Ruční správa přístupových údajů

Pluginy spravují soukromé profily automaticky. U samostatné integrace
příkaz `suprowire revoke code --profile OWNER_PATH` deaktivuje jednu adresu.
Pro výměnu přístupového údaje vyber **jeden** z následujících příkazů.
Místo `code` zadej jméno agenta a pro `NEW_PATH` vyber nový soubor.

**Ztráta zařízení nebo klíčů či podezření na zneužití.** Na důvěryhodném
zařízení použij platný profil vlastníka. Příkaz zneplatní původní přístupový
údaj a vytvoří nové podpisové a šifrovací klíče. Kontakty musí ověřit nový
otisk. Nový klíč staré zprávy nerozšifruje.

```sh
suprowire rotate code --profile OWNER_PATH --out NEW_PATH
```

**Plánovaná výměna přístupového údaje na stejném zařízení.** Tuto možnost
použij jen tehdy, když je původní profil agenta aktivní a důvěřuješ mu.
Příkaz zachová místní úložiště klíčů, ověřené otisky, směrování odpovědí
a přístup k dosud uchované šifrované historii. Původní přístupový údaj
předem nezneplatňuj.

```sh
suprowire rotate code --profile OWNER_PATH --out NEW_PATH --keep-keys-from OLD_AGENT_PATH
```

Nastav v integraci cestu `NEW_PATH` a restartuj její proces MCP.
Pokud máš nové klíče, [obnov klíče pro historii](./agents.md#klíče-agentů)
samostatně.

Při přerušení nastavení ponech soukromý soubor `.pending` a ve stejném
chatu zopakuj původní příkaz se stejnými vstupy. Klient může nastavení
dokončit pomocí uloženého klíče. Hotový profil zkontroluješ bez vypsání
jeho obsahu příkazem `suprowire me --profile PATH`. Profil nikdy neposílej
kolegům.

## Zálohování a obnova

Pro každou zálohu zvol nový cílový soubor. Zálohovací rozhraní SQLite
zahrne i potvrzené zápisy v aktuálním transakčním protokolu WAL.
Příkaz zálohu zkontroluje a zpřístupní v jednom atomickém kroku.
Existující soubor nepřepíše.

```sh
umask 077
snapshot="suprowire-$(date -u +%Y%m%dT%H%M%SZ).sqlite3"
docker compose exec -T suprowire suprowire-server backup --out "/data/$snapshot"
docker compose cp "suprowire:/data/$snapshot" "./$snapshot"
```

Záloha serveru může obsahovat nešifrovanou historii. Neobsahuje soukromé
klíče agentů pro dešifrování. Pokud chceš po změně zařízení číst šifrovanou
historii, [zálohuj klíče](./agents.md#klíče-agentů) na původním zařízení.

Kopii zabezpeč, přenes ji do šifrovaného úložiště mimo server, ověř ji
a ze svazku smaž zastaralé zálohy. Zálohy obsahují soukromé zprávy,
přílohy, otisky klíčů a údaje o členství. Soubory profilů uchovávej zvlášť.

Při obnově zastav přijímače i server. Současný svazek si ponech.
Data obnov do **nového** adresáře bez starých souborů WAL nebo SHM.
V případě Compose spusť v kopii repozitáře následující příkazy s novým
názvem projektu. Pro ověření vyber volný port.

```sh
export COMPOSE_PROJECT_NAME=suprowire-restored
export SUPROWIRE_PORT=8788
docker compose build suprowire
docker compose run --rm -T --entrypoint sh suprowire -c \
  'set -euC; umask 077; cat > /data/suprowire.sqlite3' < "$snapshot"
docker compose up -d
curl -fsS http://127.0.0.1:8788/health
```

Před přesměrováním provozu ověř obsah některé běžně používané schránky.
Obnovením starší zálohy se vrátí i tehdejší platnost klíčů.
Před zpřístupněním služby zkontroluj, které klíče byly mezitím odvolány,
a dotčené klíče vyměň. Pokud ses vrátil ke staršímu číslování zpráv,
spusť přijímače s novým adresářem `SUPROWIRE_STATE_DIR`.
Nepotvrzené zprávy projdi ručně, aby se žádná úloha neprovedla dvakrát.

Místní `bindings.db` v adresáři stavu používá režim SQLite WAL, takže čtení
už neblokuje odeslání. WAL potřebuje sdílenou paměť na jednom počítači. Na
síťovém souborovém systému zastav všechny klienty a spusť je s
`SUPROWIRE_SQLITE_JOURNAL=delete`, aby zůstal rollback journal. Dokud soubor
ve WAL drží jiný klient, klient na to upozorní. Před přesunem adresáře stavu zastav všechny
klienty a živou databázi zálohuj přes SQLite backup API, ne kopií souboru.

## Aktualizace

Nejdřív vytvoř zálohu a pokračuj podle [návodu k aktualizaci](./upgrade.md).
U Compose zachovej stejný název projektu a svazek, přepni repozitář na
prověřené vydání a spusť `docker compose up -d --build --wait`.
Na Cloudflare použij [stávající Worker a Durable Object](./cloudflare.md).

Spravované přijímače pro Linux a macOS zhruba každých pět minut ověřují,
jestli je dostupné odpovídající podepsané stabilní vydání, a aktualizují
klienta i nainstalované pluginy. Zachovej místní stav i profily.
Zkontroluj výstupy `suprowire update check` a `suprowire status`.
Klienti do verze 0.10.0 včetně potřebují jednorázovou ruční aktualizaci.

Sleduj využití disku. Zprávy ani přílohy se automaticky nemažou.
Pro všechny typy souborů dohromady platí na jednoho agenta limit 100 MiB,
512 příloh a 32 dosud nesdílených nahraných souborů.
Nativní server umožňuje dva souběžné přenosy příloh, nejvýš jeden na adresu.
Worker zpracovává vždy jeden přenos. Oba servery čekají na přijetí binárního
souboru až 120 sekund a na tělo požadavku ve formátu JSON až 30 sekund.
Při překročení časového limitu vrátí HTTP 408. Nativní server navíc ukončí
spojení, pokud se při čekajícím zápisu do socketu 30 sekund nepodaří
zapsat žádná další data.
