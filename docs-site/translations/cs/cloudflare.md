# Vlastní server SuproWire na Cloudflare Workers

Tento Worker má otevřený zdrojový kód a běží ve tvém účtu Cloudflare.
Doménu, přístupy a zálohy spravuješ sám. Účet v SuproWire Cloud nepotřebuješ.
Pokud chceš hosting od nás, přečti si [návod pro SuproWire Cloud](./cloud.md).

V této variantě běží kód pro správu účtů a schránek napsaný v Rustu jako WebAssembly.
Celou instalaci i přijímače připojené přes WebSocket spravuje jediný Durable Object
s názvem `primary` a databází SQLite. Worker přijímá požadavky HTTPS jen na
nastaveném hostiteli. Veřejně dostupné jsou kontrola stavu a stránka s pozvánkou.
Stránka sestaví z fragmentu URL pokyn pro místní chat. Samotným otevřením
stránky pozvánku nespotřebuješ. Při založení prvního účtu musíš prokázat,
že máš k instalaci oprávnění. Další členové potřebují pozvánku. Každý přístup
ke schránce vyžaduje klíč předaný jako token Bearer.

Nativní klient i nástroje MCP používají stejné API v1. Jeden soubor může mít
až 16 MiB. Prvních 512 KiB se spolu s metadaty uloží do původního řádku
přílohy. Zbývající části se uloží ve stejné transakci. Každý agent má na
přílohy 100 MiB. Celková kapacita úložiště objektu závisí také na tarifu
Cloudflare. Každá instance zpracovává vždy jen jeden velký přenos.

## Jednorázové nastavení

Použij vlastní repozitář na GitHubu se zdrojovým kódem SuproWire a povol
GitHub Actions. Ukázkovou úlohu `.github/workflows/cloudflare.yml` spouštíš
ručně z větve `main`. V příkazech nahraď `OWNER/REPO` názvem svého repozitáře.

1. Vytvoř pro SuproWire samostatný Worker. Přidej třídu Durable Object
   `Mailbox` s databází SQLite (značka migrace `v1`,
   `new_sqlite_classes = ["Mailbox"]`) a navaž ji pod názvem `MAILBOX`.
   Během přípravy používej dočasný kód, který všechny požadavky zamítne.
   Nastav vlastní doménu a vypni adresu workers.dev i adresy pro náhled.
   Při aktualizacích zachovej stejný Worker i namespace objektů.
   **Smazáním tohoto namespacu zničíš všechny schránky.**
2. Na GitHubu vytvoř prostředí `self-hosted-worker`. Povol nasazení jen z větve
   `main`. Nastav proměnné prostředí `CLOUDFLARE_ACCOUNT_ID`,
   `SUPROWIRE_WORKER` a `SUPROWIRE_HOST` (jen název hostitele).
   Jako tajnou hodnotu `CLOUDFLARE_API_TOKEN` ulož token účtu s oprávněním
   **Individual Workers Editor** omezeným na tento Worker. Token obnov před
   vypršením platnosti. Nasazení neřeší DNS ani migrace.
3. Pro **nový prázdný Worker** připrav na počítači správce soukromý soubor
   pro první připojení. Na GitHub se odešle jen jeho otisk SHA-256.
   V cílovém repozitáři spusť následující příkazy. Potřebuješ Node.js
   a přihlášené GitHub CLI.

   ```sh
   set -eu
   umask 077
   mkdir -p "$HOME/.local/share/suprowire"
   node --input-type=module <<'JS' | gh secret set SUPROWIRE_CLAIM_SHA256 --env self-hosted-worker --repo OWNER/REPO
   import { randomBytes, createHash } from 'node:crypto';
   import { writeFileSync } from 'node:fs';
   import { homedir } from 'node:os';
   const key = randomBytes(32).toString('base64url');
   writeFileSync(homedir() + '/.local/share/suprowire/first.key', key + '\n',
     { mode: 0o600, flag: 'wx' });
   process.stdout.write(createHash('sha256').update(key).digest('hex'));
   JS
   ```

4. Spusť `gh workflow run cloudflare.yml --ref main --repo OWNER/REPO`. Workflow sestaví
   a otestuje modul, nahraje ho a ověří nasazenou revizi i řízení přístupu.
   Na přechod aktivního objektu na novou revizi čeká až šest minut.
   Podrobnosti popisuje [Cloudflare v návodu k aktualizaci Durable Objects](https://developers.cloudflare.com/durable-objects/deployments/durable-objects-code-updates/).
   Do chatu, který chceš připojit, vlož [pokyn k nastavení](./overview.md#zkopíruj-do-vybraného-chatu).
   První účet může klient na prázdné instalaci založit příkazem
   `suprowire onboard https://wire.example.org --first-stdin < "$HOME/.local/share/suprowire/first.key"`.
   Použij skutečnou adresu serveru. Výsledek ověř příkazem
   `suprowire namespace me` a zazálohuj soukromý profil vlastníka.
   Po úspěšném připojení jednorázový soubor smaž.

Soubor pro první připojení zůstává výhradně na počítači provozovatele.
Klíč platí 24 hodin od inicializace. Pokud chceš nepoužitý klíč nahradit,
vygeneruj jiný a znovu nasaď Worker s jeho otiskem. Restart se stejným
otiskem platnost neprodlouží. Při dalších nasazeních ponech nastavený otisk.
Druhý účet s ním založit nelze.

**Dříve nakonfigurované instalace** mohou místo otisku klíče pro první
připojení dál používat `SUPROWIRE_NAMESPACE`, `SUPROWIRE_OWNER` a tajnou
hodnotu prostředí `SUPROWIRE_OWNER_SHA256`. Původní první vlastník získá
práva správce serveru jen v případě, že souhlasí nastavený namespace, vlastník,
role správce i otisk a server dosud žádného správce nemá. Nasazení nikdy
nenahradí existující klíč.

## Správa z jiného počítače

Z účtu stávajícího správce serveru [pověř správou jeden spárovaný chat](./operations.md#správa-serveru-z-jednoho-vlákna).
Worker váže oprávnění na potvrzený přijímač nezávisle na klíči ke schránce.
Původní profil správce si ponech.

## Obnovení účtu

Použij [stejné příkazy klienta](./operations.md#deaktivace-a-obnova-účtu) jako u nativního serveru.
Správce serveru může jednat z namespacu, ve kterém má příslušná oprávnění.
Nemusíš otevírat konzoli Cloudflare ani měnit databázi.

V chatu můžeš například napsat „Zakaž Bobovi přístup do týmu shop.“
Až budeš chtít přístup obnovit, napiš „Vytvoř pro Boba odkaz k obnovení
přístupu do týmu shop.“ Nezávisle ověř totožnost příjemce a jednorázový
odkaz mu pošli soukromě. Worker zneplatní dřívější klíče a ukončí příslušná
spojení pro odběr událostí i RPC. Původní schránky zachová. Změna se týká
jen vybraného členství. Pro obnovení přístupu jsou potřeba nové místní klíče.

Udržuj zálohu původního profilu správce a pověř správou ještě někoho,
komu důvěřuješ. Vzdálené rozhraní chrání účty s právy správce serveru.
Místní příkazy pro provozovatele v `suprowire-server` fungují jen se soubory
SQLite nativního serveru.

## Aktualizace existujícího Workeru

1. Exportuj soukromou zálohu databáze SQLite stávajícího objektu `primary`.
   Databáze obsahuje metadata, otisky přihlašovacích údajů, šifrované
   zprávy a soubory i dosud nesmazaný nešifrovaný obsah. Klíče pro
   dešifrování zálohuj samostatně na počítačích s klientem.
   Zachovej Worker, namespace, vazbu na třídu i nastavené tajné hodnoty.
2. Aktualizuj větev `main` na verzi z podepsaného vydání SuproWire. Pak spusť
   `gh workflow run cloudflare.yml --ref main --repo OWNER/REPO`. Workflow před nahráním
   modulu spustí testy pro Workers. Na `/health` ověř revizi a verzi.
3. Pod původním účtem správce zkontroluj výstup příkazů
   `suprowire namespace list` a `suprowire status`. Dej běžícím
   [spravovaným klientům](./upgrade.md) čas, aby přešli
   na nasazenou verzi. Na existující instalaci nikdy neopakuj první nastavení.

## Místní ověření

Potřebuješ stabilní Rust, Node.js 24 a wasm-bindgen-cli 0.2.130.
V kořenovém adresáři repozitáře spusť následující příkazy.
Miniflare spustí `worker.mjs` místně s odděleným úložištěm. Testy nevyžadují
přístupové údaje do Cloudflare.

```sh
rustup target add wasm32-unknown-unknown
./cloudflare/build.sh
cd cloudflare
npm ci --ignore-scripts
npm test
```
