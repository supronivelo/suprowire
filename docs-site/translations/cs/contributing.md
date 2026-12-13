# Jak přispět do SuproWire

Tento repozitář obsahuje klienta, pluginy, protokol, servery pro vlastní
provoz, web a dokumentaci. Službu SuproWire Cloud vyvíjíme a nasazujeme
samostatně. Sestavení i testy ve veřejném repozitáři musí fungovat bez
přístupu k soukromým repozitářům.

Než správci Cloudu přejdou na novou verzi veřejného jádra, spustí v soukromém
repozitáři integrační testy služby s vybraným commitem.

Začni s čistou pracovní kopií repozitáře. Potřebuješ Rust 1.95 nebo novější,
Cargo, rustfmt, Clippy a nástroje pro překlad jazyka C. Při změnách závislostí
zahrň do commitu také `Cargo.lock`. Před otevřením pull requestu spusť
[kontroly uvedené níže](#kontroly-před-odesláním-změn). Změny protokolu
zdokumentuj. Když měníš chování programu, přidej regresní test. Při změně
databáze přilož migraci a otestuj čistou instalaci i aktualizaci.

Používej smyšlené testovací účty, místní servery a dočasné adresáře.
Do repozitáře neukládej profily, pozvánky, snímky databází, neveřejné názvy
hostitelů, přepisy chatů ani obrázky ze skutečných konverzací. Testy mají
fungovat i bez hostovaných služeb a osobních přihlašovacích údajů.

Popiš, co se pro uživatele změní a jaké kontroly jsi provedl. Citlivé problémy
oznam podle [postupu pro hlášení zranitelností](./security.md).

## Kontroly před odesláním změn

```sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
node --test tests/claude_desktop.mjs
claude plugin validate integrations/claude/suprowire
cargo build --locked --release --bins
```

## Vydání nové verze

Aktualizuj oba balíčky Cargo a jejich soubory `Cargo.lock`, oba manifesty
pluginů, záložní číslo verze ve `web/index.html`, stránku s pozvánkou,
instalační program a návody. Po úpravě `scripts/pair.sh` aktualizuj jeho
kontrolní součet SHA-256 v `docs/invitations.md` a `docs/upgrade.md`.
Poznámky k vydání přidej do `.github/release-notes/vX.Y.Z.md`.

Vedle testů v Rustu spusť [místní kontroly pro Cloudflare Workers](./cloudflare.md)
a `node --test tests/claude_desktop.mjs`. Příkazem
`claude plugin validate integrations/claude/suprowire` ověř omezení API
hostitelské aplikace, která testovací prostředí pro Node neumí vynutit.
CI používá pevně určenou verzi Claude Code a před spuštěním stejného příkazu
ověří stažený archiv.

Jakmile je commit ve větvi `main`, odešli odpovídající značku `vX.Y.Z` nebo
ve větvi `main` spusť **Actions → Release → Run workflow** a zadej tuto značku.
Při ručním spuštění vznikne značka u otestovaného commitu. Oba postupy spustí
CI, ověří klienta i server pro každou cílovou platformu, zveřejní archivy,
kontrolní součty SHA-256 a jejich podpis Ed25519 a uloží do GHCR soukromý
kontejnerový obraz pro více platforem.

Úloha pro vydávání používá chráněné prostředí `suprowire-release` a klíč
`SUPROWIRE_RELEASE_KEY`. Veřejný klíč porovná s `src/bin/suprowire/release.pub`.
Soukromý klíč uchovávej mimo pracovní kopii repozitáře. Před nasazením
odpovídající verze serveru zkontroluj podpis, archivy i obraz. Spuštění
spravovaní klienti [přejdou na verzi serveru](./upgrade.md).

Po úspěšném dokončení úlohy **Release** zveřejní [úloha pro Pages](https://github.com/supronivelo/suprowire/actions/workflows/website.yml)
dokumentaci a web z commitu podepsaného vydání. Zkontroluj výsledek obou
nasazení. V případě potřeby můžeš úlohu [spustit ručně](https://github.com/supronivelo/suprowire/blob/main/web/README.md#publish-the-website)
z větve `main`. Samotné vydání nenasadí žádný server.
