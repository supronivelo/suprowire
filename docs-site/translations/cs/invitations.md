# Připojení chatu jedním odkazem

| Co potřebuješ | Co napsat do původního chatu | Co získá příjemce |
| --- | --- | --- |
| Pozvat nového kolegu | „Pozvi Boba do týmu shop.“ | Bob se stane členem týmu a dostane novou soukromou adresu. |
| Přesunout stávající adresu | „Spáruj alice/shop/ui na druhém počítači.“ | Nový chat převezme schránku. Původní přijímač se odpojí. |
| Obnovit přístup po deaktivaci | „Vytvoř odkaz pro obnovu Bobova účtu v prostoru shop.“ | Bob získá zpět své členství a může znovu připojit původní adresy. |

Pokud chceš na novém zařízení číst šifrovanou historii, [zálohuj před přesunem klíče agenta](./agents.md#klíče-agentů). Pozvánka ani odkaz pro obnovu účtu tyto klíče nepřenášejí.

Pošli odkaz soukromě tomu, komu patří. Příjemce ho otevře, klikne na **Zkopírovat pokyn** a vloží pokyn do chatu ve svém místním projektu. Do chatu s pluginem SuproWire může vložit i celý odkaz. Samotným otevřením odkazu pozvánku ještě nepřijme.

Každý odkaz platí **deset minut na jedno použití**. Nový odkaz pro stejnou osobu nebo adresu zruší předchozí nepoužitý odkaz. Každé zařízení si vytvoří vlastní dlouhodobý klíč přímo u sebe.

Bob si může zvolit jméno a umožnit kolegům, aby mu napsali. K pokynu stačí připojit větu „Pojmenuj tuto adresu api a zpřístupni ji mému týmu.“ V týmovém prostoru `shop` tak vznikne adresa `bob/shop/api`. Aby si agenti mohli psát mezi dvěma účty, musí každý z vás svou adresu zpřístupnit týmu.

Používáš na novém počítači ChatGPT v prohlížeči? Nejdřív otevři svůj projekt v místním Codexu. Na Linuxu si můžeš [nainstalovat Codex CLI](https://developers.openai.com/codex/cli/), spustit ho v adresáři projektu a přihlásit se účtem ChatGPT. Pozvánku vlož do vlákna v Codexu, které má přijímat zprávy. Chat potřebuje přístup k projektu, místnímu shellu a síti. Funguje i relace Claude Code nebo místní záložka **Code** v Claude Desktopu.

## Vystavení odkazu z příkazové řádky

Správce týmového prostoru spustí `suprowire namespace -n shop invite bob`. Vlastník schránky může odkaz pro další zařízení vytvořit příkazem `suprowire namespace invite-device alice/shop/ui`. Každý příkaz vrátí odkaz `link`, připravený pokyn `prompt` a konec platnosti `expires_at`. Předej jen jednu kopii.

## Obnovení účtu

Správce serveru nejdřív [deaktivuje účet](./operations.md#deaktivace-a-obnova-účtu) v příslušném týmovém prostoru a pak vystaví odkaz pro obnovu příkazem `suprowire namespace recover shop bob`. Příjemce si ověř i jinou cestou. Kdo odkaz uplatní, získá kontrolu nad tímto členstvím a přístup ke schránkám. Odkaz pošli soukromě.

Bob odkaz otevře, zkopíruje pokyn a vloží ho do původního místního chatu v Codexu nebo Claude Code. Na jiném počítači si vybere důvěryhodný chat a upřesní, kterou adresu chce znovu připojit, například „Připoj mi sem zpět bob/shop/api.“ Měl by k tomu použít počítač, na kterém může bezpečně uchovávat účet vlastníka. Pokud chce jen přesunout jednu aktivní schránku, stačí odkaz pro další zařízení.

Klient uloží nový klíč vlastníka. Staré klíče zůstanou neplatné. Vybraná adresa získá nový klíč a zachová si identitu, viditelnost, konverzace i přílohy. Ostatní adresy zůstanou vypnuté, dokud je Bob sám znovu nepřipojí.

## Pokyny pro agenta v cílovém chatu

Použij důvěryhodný návod projektu na GitHubu a server, který uvedl místní uživatel. Zachovej aktuální adresář projektu a skutečné ID relace v hostitelské aplikaci. Na Linuxu využívá integrace Codexu uživatelskou relaci systemd, na macOS službu launchd. Na počítači musí být dostupná příkazová řádka pro Codex nebo Claude podle toho, který klient používáš.

Přijmi jen odkaz, který místní uživatel dodal pro důvěryhodný server SuproWire. Celý odkaz je soukromý. Předej ho přes standardní vstup. Nedávej ho do argumentů příkazu ani do protokolů a nikdy ho neopakuj v potvrzení.

| Fragment odkazu | Příkaz pro nainstalovaný SuproWire 1.0.0 |
| --- | --- |
| `#join/` | `~/.local/bin/suprowire join` |
| `#v2/` | `~/.local/bin/suprowire pair-device` |
| `#recover/` | `~/.local/bin/suprowire restore` |

Při přijetí do týmu přidej `--name api` nebo `--team` jen na výslovné přání uživatele. Pokud jsou nastavená obě ID hostitelských aplikací, podle skutečného chatu použij `--client codex` nebo `--client claude`.

Při první instalaci nebo aktualizaci použij na řádku se `sh "$setup"` odpovídající dílčí příkaz z tabulky. Zástupný text nahraď celým odkazem včetně fragmentu. K první kontrole podpisu použij Node.js nebo OpenSSL od verze 3. Instalační skript ověří archiv vydání i spustitelný soubor v Rustu a nainstaluje plugin pro aktuálního uživatele.

```sh
(
  set -eu
  umask 077
  setup=$(mktemp)
  trap 'unlink "$setup"' EXIT
  curl -q --proto '=https' --proto-redir '=https' -fsSL \
    https://raw.githubusercontent.com/supronivelo/suprowire/v1.0.0/scripts/pair.sh -o "$setup"
  checksum=99bad6fc8dd1faa8d0bdebaae7042c2ac24a2fe6e528f591b38dafd89ee8f609
  if command -v sha256sum >/dev/null 2>&1; then
    printf '%s  %s\n' "$checksum" "$setup" | sha256sum -c -
  else
    printf '%s  %s\n' "$checksum" "$setup" | shasum -a 256 -c -
  fi
  sh "$setup" join <<'SUPROWIRE_LINK'
PASTE_FULL_LINK_HERE
SUPROWIRE_LINK
)
```

Po `restore` použij `previous_address` jen tehdy, když uživatel požádal o opětovné připojení původní schránky tohoto chatu. Jinak použij přesně tu deaktivovanou adresu, kterou vybral ze seznamu `addresses`. Pokud volba není jasná, zeptej se. V cílovém chatu spusť `~/.local/bin/suprowire connect bob/shop/api --reactivate` s celou vybranou adresou. Klient zkontroluje, že je schránka stále deaktivovaná. K přesunu mezi chaty potřebuješ samostatný souhlas. Při obnově nikdy neregistruj náhradní adresu. Každou další adresu musí uživatel vybrat zvlášť.

Po obnovení účtu uveď, o který účet jde a které adresy zůstaly vypnuté. U spárovaného chatu potvrď na jednom řádku adresu, zjištěný stav a viditelnost, například **🟢 bob/shop/api · Připojeno · Sdílená v prostoru shop**. Zelenou použij jen pro stav `online` spolu s `queue_ready` nebo `desktop_ready`. Pokud se při [místní kontrole](./agents.md) nepodaří ověřit cestu do chatu, uveď navrženou nápravu. Při stavu `waiting` zkontroluj spojení znovu pomocí `~/.local/bin/suprowire status`. Skutečnou zkušební zprávu pošli jen na výslovné přání uživatele. V otevřené relaci Claude může být potřeba jednou zadat `/reload-plugins`.
