#!/usr/bin/env bash
# Verifica della patch Remotek sul client (REGOLE 6.2 del repo interno).
#
# Controlla che, dopo una MR o un merge upstream, il client sia ancora Remotek:
# nome, server, chiave, API e accesso presidiato in hbb_common; metadati
# Windows; link e attribuzione; lingua; chiave che verifica custom.txt; tema
# generato; nessun trigger automatico nei workflow upstream; ogni file diverso
# dal tag upstream elencato in REMOTEK.md; server e chiave mai dal nome del
# file; nessuna chiamata automatica ai server RustDesk; il token dell'account
# del tecnico fuori dai messaggi di rendezvous; un permesso bloccato che un
# messaggio di rendezvous non puo' riaccendere; il changelog che cita
# l'hbb_common del submodule; il riquadro degli avvisi della home col colore
# del marchio e i comandi che le chiavi bloccate lasciano senza effetto
# (scheda 2FA, "Visualizza telecamera") che non si mostrano; la frase della
# home che segue i tre casi di approve_mode() invece di promettere una
# password; lo STUN solo sul server Infinitek; le richieste del PC all'API
# firmate con la sua chiave; il dialogo del server bloccato senza l'import;
# il terminale da utente col token abbassato; il lasciapassare dell'agente;
# il login del terminale senza le credenziali di Windows; la stampante remota
# spenta; exec senza pseudo-console coi figli nel Job; lo script di exec
# nella finestra della scelta.
#
# Uso:   bash .github/scripts/verifica-patch.sh
# Esce con 1 se c'e' almeno un ERRORE. Gli AVVISI non fanno fallire; con
# VERIFICA_RIGIDA=1 (lo imposta la CI) un controllo che non si puo' eseguire
# (tag upstream assente, PyYAML assente) e' un errore, non un avviso.
#
# Non confronta server e chiave con l'installazione reale: quello lo fa
# strumenti/verifica-patch-client.sh del repo interno, che ha accesso ai valori.
# Servono solo bash, git, grep, sed e python3 (con PyYAML per i workflow).
set -u
cd "$(git rev-parse --show-toplevel)" || exit 1

errori=0
avvisi=0
ok()     { printf 'ok      %s\n' "$1"; }
errore() { printf 'ERRORE  %s\n' "$1"; errori=$((errori + 1)); }
avviso() { printf 'AVVISO  %s\n' "$1"; avvisi=$((avvisi + 1)); }

contiene() { # contiene <file> <regex estesa> <descrizione>
  if [ ! -f "$1" ]; then errore "$3: manca $1"; return; fi
  if grep -Eq -- "$2" "$1"; then ok "$3"; else errore "$3  [$1]"; fi
}
non_contiene() { # non_contiene <file> <regex estesa> <descrizione>
  if [ ! -f "$1" ]; then errore "$3: manca $1"; return; fi
  if grep -Eq -- "$2" "$1"; then errore "$3  [$1]"; else ok "$3"; fi
}

# --- 1. hbb_common: nome, server, chiave, API, auto-update, accesso presidiato -
CFG=libs/hbb_common/src/config.rs
CHIAVE_UPSTREAM='OeVuKk5nlHiXp\+APNn0Y3pC1Iwpwn44JGqrQCsWqmBw='
if [ ! -f "$CFG" ]; then
  errore "submodule libs/hbb_common non inizializzato (git submodule update --init libs/hbb_common)"
else
  contiene "$CFG" 'static ref APP_NAME: RwLock<String> = RwLock::new\("Remotek"' \
    'APP_NAME e'"'"' Remotek'
  contiene "$CFG" 'static ref PROD_RENDEZVOUS_SERVER: RwLock<String> = RwLock::new\("[^"]+"' \
    'PROD_RENDEZVOUS_SERVER non e'"'"' vuoto'
  contiene "$CFG" 'pub const RS_PUB_KEY: &str = "[A-Za-z0-9+/]{43}=";' \
    'RS_PUB_KEY e'"'"' una chiave di 32 byte in base64'
  non_contiene "$CFG" "RS_PUB_KEY: &str = \"$CHIAVE_UPSTREAM\"" \
    'RS_PUB_KEY non e'"'"' la chiave del server pubblico di RustDesk'
  # OVERWRITE_SETTINGS si cerca dall'inizio della definizione e senza commenti:
  # a un merge, una nostra riga commentata accanto a quella upstream non basta.
  # Una sola definizione: la nostra dentro /* */ su righe proprie, o sotto un
  # #[cfg] che la esclude, lascerebbe compilare solo quella upstream.
  OVR='^[[:space:]]*pub static ref OVERWRITE_SETTINGS:'
  # Le stringhe si tolgono prima: il "//" di https:// (api-server) non e' un
  # commento.
  riga_ovr=$(grep -E -- "$OVR" "$CFG" | sed -E 's/"([^"\\]|\\.)*"//g')
  if printf '%s\n' "$riga_ovr" | grep -Eq -- '//|/\*'; then
    errore "OVERWRITE_SETTINGS senza commenti nella riga della definizione  [$CFG]"
  else
    ok 'OVERWRITE_SETTINGS senza commenti nella riga della definizione'
  fi
  n_ovr=$(grep -Ec -- "$OVR" "$CFG")
  if [ "$n_ovr" = 1 ]; then
    ok 'OVERWRITE_SETTINGS definito una sola volta'
  else
    errore "OVERWRITE_SETTINGS definito $n_ovr volte, atteso 1 (una riga dentro /* */ o sotto #[cfg]?)  [$CFG]"
  fi
  # Una chiave ripetuta nella riga: HashMap::from tiene l'ultima coppia, quindi
  # i controlli qui sopra e sotto, che trovano la prima con il valore giusto,
  # passerebbero anche con una seconda, piu' avanti, che la smentisce. La
  # chiave si confronta per valore: keys::OPTION_* diventa la stringa della sua
  # costante, perche' la stessa chiave si puo' scrivere anche come stringa
  # (come "2fa"), e con .to_owned() o .to_string(). Una chiave scritta in un
  # altro modo (.into(), String::from(...)) il confronto non la vede: per
  # questo le tuple della riga si contano e devono essere quante le chiavi
  # riconosciute.
  esito_rip=$(CFG="$CFG" python3 - <<'PY'
import os, re
testo = open(os.environ["CFG"], encoding="utf-8").read()
costanti = dict(re.findall(r'pub const (OPTION_[A-Z0-9_]+): &str = "([^"]*)";', testo))
righe = [r for r in testo.splitlines() if re.match(r"\s*pub static ref OVERWRITE_SETTINGS:", r)]

def tuple_della_mappa(r):
    """Le tuple dentro HashMap::from([...]): le "(" al primo livello della
    lista, con le stringhe saltate. None se la lista non si trova o non chiude."""
    i = r.find("HashMap::from([")
    if i < 0:
        return None
    i += len("HashMap::from([")
    profondita, n = 0, 0
    while i < len(r):
        c = r[i]
        if c == '"':
            i += 1
            while i < len(r) and r[i] != '"':
                i += 2 if r[i] == "\\" else 1
        elif c in "([{":
            if c == "(" and profondita == 0:
                n += 1
            profondita += 1
        elif c in ")]}":
            if profondita == 0:
                return n if c == "]" else None
            profondita -= 1
        i += 1
    return None

chiavi = []
for r in righe:
    trovate = re.findall(r'\(\s*(?:keys::(OPTION_[A-Z0-9_]+)|"([^"]*)")\s*\.to_(?:owned|string)\(\)\s*,', r)
    for nome, letterale in trovate:
        if nome and nome not in costanti:
            print("costante %s senza valore in config.rs: la chiave ripetuta non e' controllata" % nome)
        chiavi.append(costanti.get(nome, nome) if nome else letterale)
    n = tuple_della_mappa(r)
    if n is None:
        print("HashMap::from([...]) non trovata o non chiusa nella riga di OVERWRITE_SETTINGS: le chiavi non sono contate")
    elif n != len(trovate):
        print("OVERWRITE_SETTINGS ha %d coppie ma solo %d chiavi scritte come keys::OPTION_*.to_owned() o \"...\".to_owned(): una chiave scritta in un altro modo (.into(), String::from) puo' ripeterne una e vincere" % (n, len(trovate)))
ripetute = sorted({c for c in chiavi if chiavi.count(c) > 1})
if ripetute:
    print("chiavi ripetute in OVERWRITE_SETTINGS (vale l'ultima): %s" % ", ".join(ripetute))
PY
) || esito_rip="${esito_rip:-}"$'\n'"controllo delle chiavi ripetute non eseguito: python3 terminato con errore"
  if [ -z "$esito_rip" ]; then
    ok 'nessuna chiave ripetuta in OVERWRITE_SETTINGS (confronto per valore)'
  else
    while IFS= read -r r; do
      [ -n "$r" ] && errore "$r  [$CFG]"
    done <<<"$esito_rip"
  fi
  contiene "$CFG" "$OVR"'.*OPTION_ALLOW_AUTO_UPDATE\.to_owned\(\), "N"' \
    'auto-update upstream spento in OVERWRITE_SETTINGS'
  contiene "$CFG" "$OVR"'.*OPTION_APPROVE_MODE\.to_owned\(\), "click"' \
    'accesso presidiato: approve-mode forzato a click in OVERWRITE_SETTINGS (senza, bastano ID e password)'
  contiene "$CFG" "$OVR"'.*\("2fa"\.to_owned\(\), ""\.to_owned\(\)\)' \
    '2FA spenta in OVERWRITE_SETTINGS (con click il codice aprirebbe la sessione senza clic)'
  # I default di privacy del 2026-09-20 (ADR-0017): quattro funzioni, sei
  # chiavi. Prima le quattro enable-*. Il valore deve essere "N" e non la
  # stringa vuota: per le chiavi enable-* option2bool accende tutto cio' che
  # non e' esattamente "N", quindi ("", stringa vuota) le lascerebbe accese.
  for coppia in \
    'OPTION_ENABLE_LAN_DISCOVERY|rete locale: il PC non risponde piu'"'"' a chi lo cerca (rispondeva con MAC, ID, nome del PC e utente a chiunque sulla stessa rete; la porta UDP resta in ascolto come in upstream)' \
    'OPTION_ENABLE_RECORD_SESSION|registrazione della sessione spenta (copia dello schermo del cliente senza avviso)' \
    'OPTION_ENABLE_PRIVACY_MODE|modalita'"'"' privacy spenta (oscurare lo schermo contraddice l'"'"'accesso presidiato)' \
    'OPTION_ENABLE_CAMERA|videocamera spenta (su un PC aziendale e'"'"' videosorveglianza)'
  do
    chiave=${coppia%%|*}
    testo=${coppia#*|}
    contiene "$CFG" "$OVR"'.*'"$chiave"'\.to_owned\(\), "N"\.to_owned\(\)' \
      "$testo"
  done
  # Quinto controllo: la registrazione ha due porte e la seconda non passa dai
  # permessi. Con allow-auto-record-incoming il PC controllato avvia da solo un
  # registratore a ogni sessione in entrata (src/server/video_service.rs,
  # get_recorder), senza leggere enable-record-session ne' Permission::Recording
  # e senza accendere l'icona della telecamera nella finestra di accettazione.
  # Qui il valore atteso e' "N" come per allow-auto-update: per il prefisso
  # allow- option2bool accende solo l'esatto "Y".
  contiene "$CFG" "$OVR"'.*OPTION_ALLOW_AUTO_RECORD_INCOMING\.to_owned\(\), "N"\.to_owned\(\)' \
    'registrazione automatica delle sessioni in entrata spenta (partiva senza permesso e senza avviso, bastava una riga di strategia)'
  # Sesto controllo, che tiene su gli altri quattro: il client concede
  # registrazione, modalita' privacy e videocamera senza nemmeno leggere la
  # chiave enable-* appena access-mode vale "full" (src/server/connection.rs,
  # is_permission_enabled_locally). Qui il valore atteso e' la stringa vuota:
  # e' il valore neutro, quello di un'installazione appena fatta, mentre "N"
  # per questa chiave non significherebbe niente.
  contiene "$CFG" "$OVR"'.*OPTION_ACCESS_MODE\.to_owned\(\), ""\.to_owned\(\)' \
    'access-mode bloccata a vuota (con "full" il preset riaccende tre dei quattro default)'
  # Server, chiave e API bloccati da remotek-1.4.9-3 (osservazione 7 del
  # collaudo del -1): fino al -2 erano vuoti o solo un default, e Impostazioni >
  # Rete, --option, --config o una strategia li scavalcavano. I valori vengono
  # dalle costanti gia' controllate qui sopra, non da una seconda copia; il
  # relay resta vuoto perche' lo indica hbbs. allow-insecure-tls-fallback a "N"
  # (per il prefisso allow- option2bool accende solo "Y"): accesa, il nuovo
  # tentativo HTTPS verso l'API accetterebbe un certificato qualunque.
  contiene "$CFG" "$OVR"'.*OPTION_API_SERVER\.to_owned\(\), "https://[^"]+"\.to_owned\(\)' \
    'API server bloccato e in https (senza, il client ripiega su admin.rustdesk.com e chiunque lo cambia)'
  contiene "$CFG" "$OVR"'.*OPTION_CUSTOM_RENDEZVOUS_SERVER\.to_owned\(\), RENDEZVOUS_SERVERS\[0\]\.to_owned\(\)' \
    'server ID bloccato sul server Remotek (Impostazioni > Rete non lo cambia)'
  contiene "$CFG" "$OVR"'.*OPTION_KEY\.to_owned\(\), RS_PUB_KEY\.to_owned\(\)' \
    'chiave del server bloccata su RS_PUB_KEY'
  contiene "$CFG" "$OVR"'.*OPTION_RELAY_SERVER\.to_owned\(\), ""\.to_owned\(\)' \
    'server relay bloccato a vuoto (lo indica hbbs)'
  contiene "$CFG" "$OVR"'.*OPTION_ALLOW_INSECURE_TLS_FALLBACK\.to_owned\(\), "N"\.to_owned\(\)' \
    'ripiego HTTPS con certificato non valido spento e bloccato (REM-2026-005)'
  non_contiene "$CFG" 'static ref DEFAULT_SETTINGS.*OPTION_(API_SERVER|CUSTOM_RENDEZVOUS_SERVER|KEY|RELAY_SERVER)\b' \
    'server, chiave e API non sono solo un default (si scavalcherebbero)'

  server=$(sed -nE 's/.*static ref PROD_RENDEZVOUS_SERVER: RwLock<String> = RwLock::new\("([^"]*)".*/\1/p' "$CFG")
  elenco=$(sed -nE 's/^pub const RENDEZVOUS_SERVERS: &\[&str\] = &\["([^"]*)"\];.*/\1/p' "$CFG")
  api=$(sed -nE 's/.*OPTION_API_SERVER\.to_owned\(\), "https:\/\/([^"\/]*)".*/\1/p' "$CFG")
  if [ -n "$server" ] && [ "$server" = "$elenco" ] && [ "$server" = "$api" ]; then
    ok "server, elenco dei server e API puntano allo stesso host ($server)"
  else
    errore "host non coerenti: PROD_RENDEZVOUS_SERVER='$server' RENDEZVOUS_SERVERS='$elenco' API='$api'"
  fi
  case "$server$elenco$api" in
    *rustdesk*) errore "un host di RustDesk e' rimasto nella configurazione" ;;
    *) ok "nessun host di RustDesk nella configurazione" ;;
  esac
fi

# --- 2. Metadati Windows ------------------------------------------------------
RC=flutter/windows/runner/Runner.rc
contiene "$RC" 'VALUE "CompanyName", "Infinitek S\.r\.l\."' 'Runner.rc: CompanyName'
contiene "$RC" 'VALUE "ProductName", "Remotek"' 'Runner.rc: ProductName'
contiene "$RC" 'VALUE "FileDescription", "Remotek"' 'Runner.rc: FileDescription'
contiene "$RC" 'VALUE "OriginalFilename", "Remotek\.exe"' 'Runner.rc: OriginalFilename'
contiene "$RC" 'VALUE "LegalCopyright", ".*Infinitek S\.r\.l\..*RustDesk.*AGPL' \
  'Runner.rc: copyright con attribuzione a RustDesk e licenza'
contiene "$RC" 'VALUE "InternalName", "rustdesk"' \
  'Runner.rc: InternalName resta quello upstream (il nome del binario non si tocca)'
contiene libs/portable/Cargo.toml '^ProductName = "Remotek"' 'autoestraente: ProductName'
contiene libs/portable/Cargo.toml '^CompanyName = "Infinitek S\.r\.l\."' 'autoestraente: CompanyName'
contiene libs/portable/src/main.rs 'const APP_PREFIX: &str = "remotek";' \
  'autoestraente: cartella di estrazione separata da RustDesk'
contiene Cargo.toml '^name = "rustdesk"' 'Cargo.toml radice: il nome del pacchetto resta upstream'
# Editore della voce Disinstalla: lo scrivono install_me (installazione, "Click
# to upgrade", installazione sopra una versione precedente) e update_me (solo
# con --update). Un'altra riga Publisher, come quella upstream con {app_name},
# mostrerebbe il nome dell'app come editore.
WIN=src/platform/windows.rs
if [ ! -f "$WIN" ]; then
  errore "voce Disinstalla: manca $WIN"
else
  n_pub=$(grep -cF '/v Publisher /t REG_SZ /d \"Infinitek S.r.l.\"' "$WIN")
  n_tot=$(grep -cF '/v Publisher ' "$WIN")
  if [ "$n_pub" = 2 ] && [ "$n_tot" = 2 ]; then
    ok 'voce Disinstalla: editore Infinitek S.r.l. in install_me e update_me'
  else
    errore "voce Disinstalla: $n_pub righe Publisher con Infinitek S.r.l. su $n_tot, attese 2 su 2 (install_me e update_me)  [$WIN]"
  fi
fi

# --- 3. Link e attribuzione ---------------------------------------------------
INFO=flutter/lib/desktop/pages/desktop_setting_page.dart
INST=flutter/lib/desktop/pages/install_page.dart
non_contiene "$INFO" 'rustdesk\.com' 'dialogo Informazioni: nessun link a rustdesk.com'
non_contiene "$INST" 'rustdesk\.com' 'dialogo di installazione: nessun link a rustdesk.com'
# I testi del dialogo si cercano a inizio riga (prima del letterale solo
# spazi): a un merge, una nostra riga commentata accanto a quella upstream non
# basta. Due righe cominciano con "Basato su RustDesk": ognuna ha il suo
# controllo, altrimenti una coprirebbe l'assenza dell'altra.
contiene "$INFO" "^[[:space:]]*'Basato su RustDesk, AGPL-3\.0 - sorgenti'" \
  'dialogo Informazioni: attribuzione a RustDesk (AGPL 5)'
contiene "$INFO" 'github\.com/labinfinitek/remotek-client' \
  'dialogo Informazioni: link ai sorgenti (AGPL 6)'
contiene "$INFO" "^[[:space:]]*'Copyright © [0-9-]+ Infinitek S\.r\.l\.'" \
  'dialogo Informazioni: copyright Infinitek S.r.l. nel riquadro'
contiene "$INFO" "^[[:space:]]*'Basato su RustDesk, Copyright © .* Purslane Tech Pte\. Ltd\." \
  'dialogo Informazioni: attribuzione a RustDesk e Purslane nel riquadro'
non_contiene "$INFO" "^[[:space:]]*'Copyright © .*Purslane" \
  'dialogo Informazioni: niente riga upstream con la sola Purslane'
non_contiene "$INFO" 'Slogan_tip' 'dialogo Informazioni: niente slogan di RustDesk'

# --- 4. Lingua ----------------------------------------------------------------
contiene src/common.rs 'OPTION_LANGUAGE\.to_owned\(\)' 'italiano di default (load_custom_client)'
contiene src/ui_interface.rs 'matches!\(a\.0, "it" \| "en"\)' 'selettore lingue: solo it ed en'
# La voce "Predefinita" salva lang vuoto, che src/lang.rs risolve con la lingua
# di Windows: con tutte le traduzioni nel binario si aggirerebbe A4. Non viene
# da get_langs ma da language() della pagina desktop: li' defaultOptionLang
# resta solo nel ripiego upstream per una chiave fuori elenco, e le liste
# keys/values restano quelle di get_langs: una voce aggiunta in altro modo
# (costante, letterale) sarebbe la stessa Predefinita. Se python3 fallisce il
# controllo non e' eseguito, e questo e' un errore, non un ok.
esito_pred=$(python3 - "$INFO" <<'PY'
import re, sys
try:
    testo = open(sys.argv[1], encoding="utf-8").read()
except OSError:
    print("file mancante"); sys.exit(0)
corpi = re.findall(r"^  Widget language\(\) \{\n(.*?)^  \}$", testo, re.M | re.S)
if len(corpi) != 1:
    print(f"language() trovata {len(corpi)} volte, attesa 1: rileggere il selettore"); sys.exit(0)
righe = [r.strip() for r in corpi[0].splitlines() if not r.strip().startswith("//")]
dichiarazioni = ("List<String> keys = langsMap.keys.toList();",
                 "List<String> values = langsMap.values.toList();")
modifiche = [r for r in righe if not r.startswith(dichiarazioni) and re.search(
    r"\b(keys|values)\s*(\.(insert|insertAll|add|addAll)\s*\(|\+?=(?!=))", r)]
if any("'Default'" in r or '"Default"' in r for r in righe):
    print("il selettore lingue mostra di nuovo la voce Default (Predefinita)")
elif [r for r in righe if "defaultOptionLang" in r] != ["currentKey = defaultOptionLang;"]:
    print("defaultOptionLang usato nel selettore lingue oltre al ripiego: la voce Predefinita e' tornata?")
elif modifiche:
    print(f"elenco lingue cambiato in language() ({modifiche[0]}): la voce Predefinita e' tornata?")
PY
) || esito_pred="controllo della voce Predefinita non eseguito: python3 terminato con errore"
if [ -z "$esito_pred" ]; then
  ok 'selettore lingue: nessuna voce "Predefinita" (seguirebbe la lingua di Windows)'
else
  errore "$esito_pred  [$INFO]"
fi

# --- 5. Chiave dei client personalizzati (custom.txt) --------------------------
# read_custom_client applica il custom.txt accanto all'eseguibile, cioe' le
# impostazioni per cliente, anche di sicurezza: `override-settings` scrive nello
# stesso OVERWRITE_SETTINGS della sezione 1 e vince sui default forzati, accesso
# presidiato compreso. La chiave cablata che ne verifica la firma deve essere la
# nostra (ADR-0003): con quella di RustDesk noi non possiamo firmare nulla e un
# file firmato da loro passerebbe. Si legge il corpo della funzione, non il file:
# una seconda costante altrove, o un merge che riporta quella upstream, non deve
# passare per un grep contento. Il valore della costante da solo non basta:
# servono anche le due righe che la usano, perche' senza `get_rs_pk(KEY)` la
# chiave giusta non arriva alla verifica e senza `sign::verify` vale qualunque
# custom.txt, firmato o no. Se python3 fallisce il controllo non e' eseguito ed
# e' un errore.
CHIAVE_CUSTOM='P0M92FARVRfUC+84V77gcMlFV8Xmk4Q1exLp58xJir0='
CHIAVE_CUSTOM_RUSTDESK='5Qbwsde3unUcJBtrx9ZkvUmwFNoExHzpryHuPUdqlWM='
esito_custom=$(python3 - src/common.rs "$CHIAVE_CUSTOM" "$CHIAVE_CUSTOM_RUSTDESK" <<'PY'
import re, sys
percorso, nostra, rustdesk = sys.argv[1:4]
try:
    testo = open(percorso, encoding="utf-8").read()
except OSError:
    print("file mancante"); sys.exit(0)
corpi = re.findall(r"^pub fn read_custom_client\(config: &str\) \{\n(.*?)^\}$", testo, re.M | re.S)
if len(corpi) != 1:
    print(f"read_custom_client trovata {len(corpi)} volte, attesa 1: rileggere"); sys.exit(0)
righe = [re.sub(r"\s+", " ", r).strip() for r in corpi[0].splitlines()]
righe = [r for r in righe if r and not r.startswith("//")]
chiavi = [m.group(1) for m in (re.fullmatch(r'const KEY: &str = "([^"]*)";', r) for r in righe) if m]
attese = ["let Some(pk) = get_rs_pk(KEY) else {", "let Ok(data) = sign::verify(&data, &pk) else {"]
mancanti = [a for a in attese if a not in righe]
if chiavi != [nostra]:
    print("la chiave che verifica custom.txt non e' quella Remotek: "
          + (", ".join(chiavi) or "nessuna costante KEY nella funzione"))
elif mancanti:
    print("read_custom_client non verifica piu' la firma con quella chiave, righe mancanti: "
          + " | ".join(mancanti))
elif any(rustdesk in r for r in righe):
    print("la chiave pubblica di RustDesk e' tornata dentro read_custom_client")
PY
) || esito_custom="controllo della chiave di custom.txt non eseguito: python3 terminato con errore"
if [ -z "$esito_custom" ]; then
  ok "custom.txt verificato con la chiave pubblica Remotek (la privata non sta in nessun repo)"
else
  errore "$esito_custom  [src/common.rs]"
fi
# Fuori di li', la STRINGA base64 della chiave del server pubblico di RustDesk
# non deve comparire in nessun file versionato del fork, submodule compreso.
# Ammessa solo in src/lang/ (li' e' dentro un esempio di ID), nel modulo di test
# di src/custom_server.rs (valore atteso di un nome di file firmato, strada gia'
# chiusa dalla sezione 9) e in questo script.
#
# Cosa questo controllo NON prova: e' un confronto di stringhe, non un censimento
# delle chiavi. Nel fork resta viva una SECONDA chiave pubblica di RustDesk, in
# forma di array di byte e quindi invisibile a un grep sul base64: `const PK` di
# get_custom_server_from_config_string (src/custom_server.rs), che con
# sign::verify convalida i payload di `--config`. Sostituirla e' una decisione a
# parte (ADR-0015, che intanto ha chiuso la strada del nome del file); i due
# controlli in fondo alla sezione la tengono ferma.
#
# git grep legge i file tracciati e, nel solo superprogetto, anche quelli non
# ancora in indice (--untracked non si combina con --recurse-submodules): un
# file nuovo dentro libs/hbb_common lo vede solo dopo un `git add` li' dentro.
CS=src/custom_server.rs
# Estremi del modulo di test: dalla riga #[cfg(test)] alla prima graffa di
# chiusura in colonna zero. Esonerare "tutto cio' che segue #[cfg(test)]"
# lascerebbe passare una funzione aggiunta in fondo; contare le graffe le
# conterebbe anche dentro stringhe e commenti, e una sola graffa spaiata in un
# nome di file di prova farebbe sparire l'esenzione e accendere un rosso finto.
estremi=$(python3 - "$CS" <<'PY'
import sys
try:
    righe = open(sys.argv[1], encoding="utf-8").read().splitlines()
except OSError:
    righe = []
inizio = next((i for i, r in enumerate(righe, 1) if r.startswith("#[cfg(test)]")), 0)
fine = 0
if inizio:
    fine = next((i for i, r in enumerate(righe, 1) if i > inizio and r.rstrip() == "}"), 0)
print(inizio, fine)
PY
) || estremi=''
trovate=$( { git grep --recurse-submodules -nF -e "$CHIAVE_CUSTOM_RUSTDESK" -- . ;
             git grep --untracked -nF -e "$CHIAVE_CUSTOM_RUSTDESK" -- . ; } 2>/dev/null | sort -u)
if [ -z "$estremi" ]; then
  errore "controllo della chiave di RustDesk fuori da read_custom_client non eseguito: python3 terminato con errore  [$CS]"
elif [ "${estremi%% *}" != 0 ] && [ "${estremi##* }" = 0 ]; then
  errore "modulo di test di $CS senza graffa di chiusura in colonna zero: esenzione non calcolabile  [$CS]"
elif ! printf '%s\n' "$trovate" | grep -q .; then
  # la stringa sta in decine di src/lang/*.rs: zero righe vuol dire scansione non avvenuta
  errore "scansione della chiave di RustDesk non eseguita: git grep non ha trovato nemmeno le occorrenze di src/lang/"
else
  fuori=$(printf '%s\n' "$trovate" |
    awk -F: -v cs="$CS" -v i="${estremi%% *}" -v f="${estremi##* }" -v me=".github/scripts/verifica-patch.sh" '
      $1 ~ /^src\/lang\// { next }
      $1 == me { next }
      ($1 == cs && f > 0 && $2 >= i && $2 <= f) { next }
      { print $1 ":" $2 }')
  if [ -z "$fuori" ]; then
    ok "la stringa della chiave pubblica di RustDesk non compare fuori da src/lang/ e dal modulo di test di $CS"
  else
    while IFS= read -r r; do
      [ -n "$r" ] && errore "chiave pubblica di RustDesk in $r: se verifica qualcosa va sostituita con la nostra"
    done <<<"$fuori"
  fi
fi
# E una seconda chiave in forma di array di byte non deve entrare di nascosto.
# Due controlli, tutti e due limitati:
#  - dentro $CS: `const PK` e' l'unico array di 32 byte a valori diversi, ha il
#    valore noto di RustDesk, e le sole righe che verificano una firma restano
#    le due di get_custom_server_from_config_string; cosi' una seconda chiave
#    scritta li' dentro, anche inline (`sign::PublicKey([...])`), non passa;
#  - fuori: nessun altro .rs assegna 32 valori diversi tra loro a un array di
#    byte, scritto `[u8; 32]` o `&[u8]`. Si cerca l'assegnazione, non il tipo:
#    `[u8; 32]` in una firma (hbb_common constant_time_eq_32) non e' una chiave
#    cablata, e 32 valori uguali sono un buffer azzerato, non una chiave.
# Cosa NON vedono: una chiave che non sia l'assegnazione di un array di byte
# scritto valore per valore, cioe' passata inline a una chiamata fuori da $CS
# (`sign::PublicKey([...])`), letta con `include_bytes!`, scritta come stringa
# esadecimale o in un base64 diverso da quello cercato qui sopra. Il perno resta
# chi chiama sign::verify: fuori da $CS lo controlla solo il primo controllo
# della sezione, e solo dentro read_custom_client.
PK_NOTA='88, 168, 68, 104, 60, 5, 163, 198, 165, 38, 12, 85, 114, 203, 96, 163, 70, 48, 0, 131, 57, 12, 46, 129, 83, 17, 84, 193, 119, 197, 130, 103'
PATT_ARRAY=( -e '\[u8; *32\] *= *&?\[' -e '&\[u8\] *= *&?\[' )
array=$( { git grep --recurse-submodules -lE "${PATT_ARRAY[@]}" -- '*.rs' ;
           git grep --untracked -lE "${PATT_ARRAY[@]}" -- '*.rs' ; } 2>/dev/null | sort -u)
if ! printf '%s\n' "$array" | grep -qxF "$CS"; then
  errore "scansione degli array di 32 byte non eseguita: git grep non ha trovato nemmeno const PK di $CS  [$CS]"
else
  esito_pk=$(python3 - "$CS" "$PK_NOTA" $array <<'PY'
import re, sys
cs, attesi = sys.argv[1], sys.argv[2]
altri = [f for f in sys.argv[3:] if f != cs]
ASSEGN = re.compile(r"(?:\[u8; *32\]|&\[u8\]) *= *&?\[(.*?)\]", re.S)

def chiavi(testo):
    # solo gli array scritti valore per valore, di 32 valori e non tutti uguali:
    # [0u8; 32] e 32 zeri sono un buffer, non una chiave.
    fuori = []
    for m in ASSEGN.finditer(testo):
        v = [x.strip() for x in m.group(1).split(",") if x.strip()]
        if len(v) == 32 and len(set(v)) > 1:
            fuori.append(", ".join(v))
    return fuori

guai = []
try:
    testo = open(cs, encoding="utf-8").read()
except OSError:
    print(f"{cs} mancante: rileggere chi verifica i payload di --config"); sys.exit(0)
if chiavi(testo) != [attesi]:
    guai.append(f"in {cs} const PK non e' piu' l'unico array di 32 byte non banale, o non e' piu' la chiave nota di RustDesk: rileggere chi la usa prima di accettarla")
corpi = re.findall(
    r"^fn get_custom_server_from_config_string\(s: &str\) -> ResultType<CustomServer> \{\n(.*?)^\}$",
    testo, re.M | re.S)
if len(corpi) != 1:
    guai.append(f"get_custom_server_from_config_string trovata {len(corpi)} volte in {cs}, attesa 1: rileggere")
elif "sign::PublicKey(*PK)" not in corpi[0] or "sign::verify(" not in corpi[0]:
    guai.append(f"in {cs} i payload di --config non sono piu' verificati con const PK: rileggere")
elif testo.count("sign::verify(") != 1 or testo.count("sign::PublicKey(") != 1:
    guai.append(f"in {cs} c'e' piu' di una verifica di firma: la seconda puo' portarsi dietro un'altra chiave")
for f in altri:
    try:
        altro = open(f, encoding="utf-8").read()
    except OSError:
        guai.append(f"{f} illeggibile: controllare a mano l'array di 32 byte")
        continue
    if chiavi(altro):
        guai.append(f"array di 32 byte non previsto in {f}: controllare se e' una chiave")
print("\n".join(guai))
PY
) || esito_pk="controllo delle chiavi in forma di array non eseguito: python3 terminato con errore"
  if [ -z "$esito_pk" ]; then
    ok "in $CS l'unica chiave in forma di array resta const PK, quella nota di RustDesk (payload di --config, ADR-0015); nessun altro .rs assegna 32 valori diversi a un array di byte"
  else
    while IFS= read -r r; do
      [ -n "$r" ] && errore "$r"
    done <<<"$esito_pk"
  fi
fi

# --- 6. Tema generato -----------------------------------------------------------
if python3 brand/genera_tema.py --check >/dev/null 2>&1; then
  ok "flutter/lib/brand.g.dart e' aggiornato rispetto a brand/brand.toml"
else
  errore "flutter/lib/brand.g.dart non corrisponde a brand/brand.toml (python3 brand/genera_tema.py)"
fi

# --- 7. Nessun trigger automatico nei workflow ----------------------------------
# Un merge upstream puo' riportare cron, push e pull_request: un build dura
# circa un'ora e mezza e un tag upstream pubblicherebbe una release.
esito_wf=$(python3 - <<'PY'
import glob, sys
try:
    import yaml
except ImportError:
    print("SENZA-YAML"); sys.exit(0)
AMMESSI = {"workflow_dispatch", "workflow_call"}
NOSTRI = {".github/workflows/remotek-controlli.yml": AMMESSI | {"push", "pull_request"},
          ".github/workflows/remotek-cli.yml": AMMESSI | {"pull_request"}}
for f in sorted(glob.glob(".github/workflows/*.y*ml")):
    with open(f, encoding="utf-8") as fh:
        d = yaml.safe_load(fh) or {}
    on = d.get("on", d.get(True))          # YAML 1.1 legge la chiave `on` come True
    trig = {on} if isinstance(on, str) else set(on or [])
    extra = trig - NOSTRI.get(f, AMMESSI)
    if extra:
        print(f"{f}: {', '.join(sorted(extra))}")
PY
)
if [ "$esito_wf" = "SENZA-YAML" ]; then
  msg="PyYAML non disponibile: trigger dei workflow non controllati"
  if [ "${VERIFICA_RIGIDA:-0}" = "1" ]; then errore "$msg"; else avviso "$msg"; fi
elif [ -n "$esito_wf" ]; then
  while IFS= read -r r; do errore "trigger automatico in $r"; done <<<"$esito_wf"
else
  ok "nessun workflow parte da solo (solo workflow_dispatch e workflow_call; remotek-controlli su push e PR, remotek-cli su PR)"
fi

# --- 8. Ogni file diverso da upstream e' elencato in REMOTEK.md -----------------
tag=$(sed -nE 's/^Base upstream: \*\*RustDesk [^*]+\*\* \(tag `([^`]+)`\).*/\1/p' REMOTEK.md | head -n 1)
base=""
for ref in "refs/tags/$tag" "refs/remotek-upstream/$tag"; do
  if [ -n "$tag" ] && git rev-parse -q --verify "$ref^{commit}" >/dev/null 2>&1; then base=$ref; break; fi
done
if [ -z "$tag" ]; then
  errore "REMOTEK.md non dichiara il tag upstream di base"
elif [ -z "$base" ]; then
  msg="tag upstream $tag non presente in questo clone: elenco dei file non controllato (git fetch --no-tags https://github.com/rustdesk/rustdesk refs/tags/$tag:refs/remotek-upstream/$tag)"
  if [ "${VERIFICA_RIGIDA:-0}" = "1" ]; then errore "$msg"; else avviso "$msg"; fi
else
  fuori=$(git diff --name-only "$base" HEAD | python3 -c '
import itertools, re, sys
dichiarati = set()
for riga in open("REMOTEK.md", encoding="utf-8"):
    if not riga.startswith("| `"):
        continue
    prima = riga.split(" | ")[0]
    for voce in re.findall(r"`([^`]+)`", prima):
        m = re.fullmatch(r"(.*)\{([^}]+)\}(.*)", voce)     # `a/{b,c}.yml`
        dichiarati.update([m.group(1) + x + m.group(3) for x in m.group(2).split(",")] if m else [voce])
for f in sys.stdin.read().split():
    if f not in dichiarati and not any(d.endswith("/") and f.startswith(d) for d in dichiarati):
        print(f)
')
  if [ -n "$fuori" ]; then
    while IFS= read -r f; do errore "$f e' diverso da $tag ma non e' elencato in REMOTEK.md"; done <<<"$fuori"
  else
    n=$(git diff --name-only "$base" HEAD | wc -l)
    ok "i $n file diversi da $tag sono tutti elencati in REMOTEK.md"
  fi
fi

# --- 9. Server e chiave mai dal nome del file -----------------------------------
# Un exe rinominato "...host=<server>,key=<chiave>.exe" (anche il portable, che
# passa il nome esterno in RUSTDESK_APPNAME) andrebbe su un server altrui col
# nostro marchio. Tutti gli usi passano da get_license_from_exe_name, che deve
# restituire solo un errore; a un merge upstream una nuova chiamata al parser
# o una nuova lettura di RUSTDESK_APPNAME riaprirebbe la strada senza conflitti.
WIN=src/platform/windows.rs
esito_nome=$(python3 - "$WIN" <<'PY'
import re, sys
try:
    testo = open(sys.argv[1], encoding="utf-8").read()
except OSError:
    print("file mancante"); sys.exit(0)
n = len(re.findall(r"\bfn get_license_from_exe_name\b", testo))
if n != 1:
    print(f"get_license_from_exe_name definita {n} volte, attesa 1"); sys.exit(0)
m = re.search(r"\bfn get_license_from_exe_name\(\)[^{]*\{\n(.*?)^\}", testo, re.M | re.S)
corpo = [r.strip() for r in (m.group(1) if m else "").splitlines()]
corpo = [r for r in corpo if r and not r.startswith("//")]
if len(corpo) != 1 or not re.fullmatch(r'bail!\("[^"]*"\);?', corpo[0]):
    print("get_license_from_exe_name non restituisce solo un errore: il nome del file torna a decidere server e chiave")
PY
)
if [ -n "$esito_nome" ]; then
  errore "$esito_nome  [$WIN]"
else
  ok "get_license_from_exe_name restituisce solo un errore: server e chiave mai dal nome del file"
fi
# Fuori dal parser (custom_server.rs) e dallo strumento naming.rs e' ammessa
# una sola chiamata: "--config <stringa>" di core_main.rs, che non legge il nome.
chiamate=$(grep -rnE --include='*.rs' 'get_custom_server_from_string[[:space:]]*\(' src |
  grep -vE '^src/(custom_server|naming)\.rs:' | grep -vE '^[^:]+:[0-9]+:[[:space:]]*//')
n_cfg=$(printf '%s\n' "$chiamate" | grep -c '^src/core_main\.rs:')
altre=$(printf '%s\n' "$chiamate" | grep -v '^src/core_main\.rs:' | grep .)
if [ -z "$altre" ] && [ "$n_cfg" -le 1 ]; then
  ok "il parser del nome del file e' chiamato al piu' da --config (core_main.rs)"
else
  while IFS= read -r r; do
    [ -n "$r" ] && errore "chiamata non prevista al parser del nome del file in $(cut -d: -f1-2 <<<"$r"): rileggere"
  done <<<"$altre"
  [ "$n_cfg" -le 1 ] || errore "core_main.rs chiama il parser del nome del file $n_cfg volte, attesa 1 (--config)"
fi
# Il controllo qui sopra scarta custom_server.rs: il parser deve quindi restare
# una funzione pura. Fuori dal file si vede solo get_custom_server_from_string
# e nessuna riga legge il nome dell'exe o l'ambiente; altrimenti un helper nuovo
# li' (current_exe() + parser) chiamato da common.rs sfuggirebbe.
CS=src/custom_server.rs
esito_parser=$(python3 - "$CS" <<'PY'
import re, sys
try:
    testo = open(sys.argv[1], encoding="utf-8").read()
except OSError:
    print("file mancante"); sys.exit(0)
testo = re.sub(r"/\*.*?\*/", "", testo, flags=re.S)
righe = [r for r in testo.splitlines() if not r.strip().startswith("//")]
pub = re.findall(r'^[ \t]*pub(?:\([^)]*\))?[ \t]+(?:(?:const|async|unsafe|extern(?:[ \t]+"[^"]*")?)[ \t]+)*fn[ \t]+(\w+)',
                 "\n".join(righe), re.M)
if pub != ["get_custom_server_from_string"]:
    print("funzioni pubbliche: " + (", ".join(pub) or "nessuna") + "; attesa solo get_custom_server_from_string")
env = [r.strip() for r in righe if re.search(r"current_exe|\benv::", r)]
if env:
    print("il parser legge il nome dell'exe o l'ambiente: " + env[0])
PY
)
if [ -z "$esito_parser" ]; then
  ok "il parser del nome del file resta puro (solo get_custom_server_from_string, niente exe ne' ambiente)"
else
  while IFS= read -r r; do
    errore "$r  [$CS]"
  done <<<"$esito_parser"
fi
lettori=$(grep -rnE --include='*.rs' 'PORTABLE_APPNAME_RUNTIME_ENV_KEY|RUSTDESK_APPNAME' src |
  grep -vE '^[^:]+:[0-9]+:[[:space:]]*//' |
  grep -vE '^src/common\.rs:[0-9]+:pub const PORTABLE_APPNAME_RUNTIME_ENV_KEY: &str = "RUSTDESK_APPNAME";$')
if [ -z "$lettori" ]; then
  ok "nessuno legge RUSTDESK_APPNAME (il nome del file del portable)"
else
  while IFS= read -r r; do
    errore "RUSTDESK_APPNAME letto in $(cut -d: -f1-2 <<<"$r"): se ne ricava server o chiave va spento"
  done <<<"$lettori"
fi

# --- 10. Silenzio verso i server RustDesk ---------------------------------------
# Il client non chiama RustDesk da solo, ma non perche' abbiamo tolto codice
# (patch minima): il silenzio poggia su codice upstream che non tocchiamo, e un
# merge che lo cambi non da' conflitti. I punti:
#  - il controllo versione (version_check_request, api.rustdesk.com) passa solo
#    da do_check_software_update; la chiamano check_software_update, che esce
#    per is_custom_client() (vero perche' APP_NAME non e' RustDesk), e
#    check_update dell'updater, che esce se allow-auto-update non e' Y (N in
#    OVERWRITE_SETTINGS, che Config::get_option legge per primo) e il controllo
#    non e' manuale (manually_check_update non ha chiamanti). Dopo, l'updater
#    scaricherebbe ed eseguirebbe l'installer di RustDesk;
#  - il ripiego admin.rustdesk.com di get_api_server_ vale solo senza server:
#    get_custom_rendezvous_server restituisce PROD_RENDEZVOUS_SERVER (sezione 1);
#  - nessun altro host *.rustdesk.com nel codice Rust, fuori da commenti e test,
#    ne' nel Dart di flutter/lib, fuori dalle righe di commento (i link a
#    rustdesk.com/docs e al sito non sono server e non si contano).
# Si legge il sorgente senza commenti e con le stringhe separate dal codice, non
# per righe. Una guardia conta solo se e' un'istruzione del corpo della sua
# funzione, fuori da blocchi e senza un attributo davanti: un #[cfg] la
# toglierebbe da qualche build, come se non ci fosse. Un ERRORE chiede di
# rileggere il punto indicato e poi aggiornare il controllo; se python3
# fallisce il controllo non e' eseguito ed e' un errore.
esito_sil=$(python3 - <<'PY'
import os, re, sys

def vuoto(s):
    return re.sub(r"[^\n]", " ", s)

TOKEN = re.compile(r"""//|/\*|(?<!\w)b?r#*"|"|'""")
CARATTERE = re.compile(r"""'(?:\\(?:x[0-9a-fA-F]{2}|u\{[0-9a-fA-F]{1,6}\}|.)|[^\\'\n])'""")

def spoglia(t):
    # (codice, maschera), lunghi come t e con gli stessi a capo: in codice i
    # commenti sono spazi, in maschera anche l'interno di stringhe e caratteri.
    cod, mas, i, n = [], [], 0, len(t)
    while i < n:
        m = TOKEN.search(t, i)
        a = m.start() if m else n
        cod.append(t[i:a]); mas.append(t[i:a])
        if not m:
            break
        g = m.group()
        if g in ("//", "/*"):
            if g == "//":
                j = t.find("\n", a)
                j = n if j < 0 else j
            else:                                   # i /* */ si annidano
                p, j = 1, a + 2
                while j < n and p:
                    if t.startswith("/*", j): p, j = p + 1, j + 2
                    elif t.startswith("*/", j): p, j = p - 1, j + 2
                    else: j += 1
            cod.append(vuoto(t[a:j])); mas.append(vuoto(t[a:j]))
        elif g == "'":                              # carattere o lifetime
            c = CARATTERE.match(t, a)
            j = c.end() if c else a + 1
            cod.append(t[a:j]); mas.append("'" + vuoto(t[a + 1:j - 1]) + "'" if c else "'")
        else:                                       # stringa, anche r#"..."#
            chiusa = '"' + "#" * g.count("#")
            if "r" in g:
                k = t.find(chiusa, m.end())
                k = n if k < 0 else k
            else:
                k = m.end()
                while k < n and t[k] != '"':
                    k += 2 if t[k] == "\\" else 1
                k = min(k, n)
            j = min(k + len(chiusa), n)
            cod.append(t[a:j]); mas.append(g + vuoto(t[m.end():k]) + t[k:j])
        i = j
    return "".join(cod), "".join(mas)

GRAFFE = re.compile(r"[{}]")
def chiudi(mas, a):
    p = 0
    for g in GRAFFE.finditer(mas, a):
        p += 1 if g.group() == "{" else -1
        if p == 0:
            return g.start()
    return len(mas)

def funzioni(mas):
    # [(nome, inizio, fine)] del corpo di ogni fn che ne ha uno
    out = []
    for m in re.finditer(r"\bfn\s+(\w+)", mas):
        j, p = m.end(), 0
        while j < len(mas) and not (p == 0 and mas[j] in "{;"):
            p += {"(": 1, "[": 1, ")": -1, "]": -1}.get(mas[j], 0)
            j += 1
        if j < len(mas) and mas[j] == "{":
            out.append((m.group(1), j + 1, chiudi(mas, j)))
    return out

def sorgenti():
    for radice in ("src", "libs"):
        for d, sotto, nomi in os.walk(radice):
            sotto[:] = sorted(x for x in sotto if x not in ("target", ".git"))
            for f in sorted(nomi):
                if f.endswith(".rs"):
                    yield os.path.join(d, f)
TESTI = {}
for f in sorgenti():
    with open(f, encoding="utf-8", errors="replace") as fh:
        TESTI[f] = fh.read()
C, U = "src/common.rs", "src/updater.rs"
H, L = "libs/hbb_common/src/config.rs", "libs/hbb_common/src/lib.rs"
mancanti = [f for f in (C, U, H, L) if f not in TESTI]
if mancanti:                    # senza questi file ogni "nessun uso" sarebbe falso
    print("ERRORE\tmancano " + ", ".join(mancanti) + ": silenzio verso RustDesk non controllato")
    sys.exit(0)
ANALISI = {}
def analisi(f):
    if f not in ANALISI:
        cod, mas = spoglia(TESTI[f])
        ANALISI[f] = (cod, mas, funzioni(mas))
    return ANALISI[f]
def riga(s, pos):
    return s.count("\n", 0, pos) + 1
def dentro(fns, pos):                               # la fn piu' interna
    c = [(a, n) for n, a, b in fns if a <= pos < b]
    return max(c)[1] if c else None
def compatto(s):
    return re.sub(r"\s+", "", s)
def esito(buono, bene, male):
    print(("ok\t" + bene) if buono else ("ERRORE\t" + male))

def unica(f, nome, dove=None):
    # (riga, corpo, corpo in maschera) della sola fn `nome` in f (o nei tratti
    # `dove`), o None
    cod, mas, fns = analisi(f)
    c = [(a, b) for n, a, b in fns if n == nome and (dove is None or any(x <= a < y for x, y in dove))]
    if len(c) != 1:
        print("ERRORE\t%s definita %d volte in %s, attesa 1: rileggere" % (nome, len(c), f))
        return None
    return riga(mas, c[0][0]), cod[c[0][0]:c[0][1]], mas[c[0][0]:c[0][1]]

def in_testa(k, a):
    # vero se in k (corpo compattato della maschera: le graffe sono solo
    # codice) la posizione a apre un'istruzione del corpo: fuori da blocchi e
    # dopo `;` o `}`, non dopo un attributo come #[cfg(...)]
    p = k[:a]
    return p.count("{") == p.count("}") and (p == "" or p[-1] in ";}")

def usi(nome):
    # "file:riga (funzione)" di ogni uso di `nome` nel codice: niente
    # commenti, stringhe, la definizione stessa e le righe `use`
    pat = re.compile(r"(?<!\w)" + re.escape(nome) + r"(?!\w)")
    out = []
    for f in sorted(TESTI):
        if nome not in TESTI[f]:
            continue
        cod, mas, fns = analisi(f)
        imp = [(u.start(), u.end()) for u in re.finditer(r"\buse\b[^;]*;", mas)]
        for m in pat.finditer(mas):
            p = m.start()
            if re.search(r"\bfn\s+$", mas[max(0, p - 12):p]) or any(a <= p < b for a, b in imp):
                continue
            out.append((f, riga(mas, p), dentro(fns, p)))
    return out
def fuori(elenco, ammessi):
    return ["%s:%d (%s)" % (f, r, fn or "fuori da funzioni") for f, r, fn in elenco if (f, fn) not in ammessi]

P = r"(?:(?:crate|hbb_common|config|common|keys)::)*"   # prefissi di percorso

x, y = unica(C, "is_custom_client"), unica(C, "get_app_name")
if x and y:
    esito(re.fullmatch(P + r'get_app_name\(\)!="RustDesk"', compatto(x[1]))
          and re.fullmatch(P + r"APP_NAME\.read\(\)\.unwrap\(\)\.clone\(\)", compatto(y[1])),
          "is_custom_client() e' vero perche' APP_NAME non e' RustDesk",
          "is_custom_client() o get_app_name() non dipendono piu' solo da APP_NAME: rileggere, "
          "da li' dipende il controllo versione verso api.rustdesk.com  [%s:%d]" % (C, x[0]))

x = unica(C, "check_software_update")
if x:
    esito(re.match(r"if" + P + r"is_custom_client\(\)\{return;?\}", compatto(x[1])),
          "check_software_update() esce per prima cosa se is_custom_client()",
          "check_software_update() non esce piu' per prima cosa con is_custom_client(): "
          "la GUI interrogherebbe api.rustdesk.com  [%s:%d]" % (C, x[0]))

male = fuori(usi("do_check_software_update"), {(C, "check_software_update"), (U, "check_update")})
esito(not male, "do_check_software_update() (api.rustdesk.com) e' chiamata solo da check_software_update e check_update",
      "do_check_software_update() chiamata fuori dalle due guardie, in " + ", ".join(male) +
      ": interrogherebbe api.rustdesk.com")

male = fuori(usi("version_check_request"), {(C, "do_check_software_update")})
esito(not male, "version_check_request() (l'indirizzo api.rustdesk.com) si usa solo in do_check_software_update",
      "version_check_request() usata anche in " + ", ".join(male) + ": un'altra strada verso api.rustdesk.com")

x = unica(U, "check_update")
if x:
    k = compatto(x[2])
    g = re.search(r"if!\(manually\|\|" + P + r"Config::get_bool_option\(" + P +
                  r"OPTION_ALLOW_AUTO_UPDATE\)\)\{returnOk\(\(\)\);?\}", k)
    c = re.search(r"do_check_software_update\(", k)    # senza spazi: niente \b
    esito(g and in_testa(k, g.start()) and (c is None or g.end() <= c.start()),
          "check_update() dell'updater esce se allow-auto-update non e' Y e il controllo non e' manuale",
          "check_update() non esce piu' con allow-auto-update spento prima di do_check_software_update: "
          "l'updater scaricherebbe l'installer di RustDesk  [%s:%d]" % (U, x[0]))

male = fuori(usi("manually_check_update"), set()) + fuori(usi("check_update"), {(U, "start_auto_update_check_")})
for f in sorted(TESTI):
    if "CheckUpdate" in TESTI[f]:
        cod, mas, fns = analisi(f)
        male += ["%s:%d (%s, invio di CheckUpdate)" % (f, riga(mas, m.start()), dentro(fns, m.start()))
                 for m in re.finditer(r"\bsend\s*\(\s*(?:\w+::)*CheckUpdate\b", mas)
                 if (f, dentro(fns, m.start())) != (U, "manually_check_update")]
esito(not male, "il controllo manuale (scavalca allow-auto-update) parte solo da manually_check_update, che non ha chiamanti",
      "l'updater puo' partire in modo manuale, scavalcando allow-auto-update: " + ", ".join(male))

cod, mas, fns = analisi(H)
blocchi = [(m.end(), chiudi(mas, m.end() - 1)) for m in re.finditer(r"^impl\s+Config\s*\{", mas, re.M)]
x, y, z = unica(H, "get_option", blocchi), unica(H, "get_bool_option", blocchi), unica(H, "get_or")
if x and y and z:
    esito(compatto(x[1]).startswith("get_or(&OVERWRITE_SETTINGS,")
          and re.fullmatch(r"option2bool\(k,&(?:Self|Config)::get_option\(k\)\)", compatto(y[1]))
          and compatto(z[1]) == "a.read().unwrap().get(k).or(b.get(k)).or(c.read().unwrap().get(k)).cloned()",
          "Config::get_option legge per primo OVERWRITE_SETTINGS (allow-auto-update N e approve-mode click vincono)",
          "Config::get_option/get_bool_option/get_or non danno piu' la precedenza a OVERWRITE_SETTINGS: "
          "rileggere, ne dipendono auto-update spento e accesso presidiato  [%s:%d]" % (H, x[0]))

x, y = unica(C, "get_api_server_"), unica(C, "get_custom_rendezvous_server")
if x and y:
    k = compatto(x[1])
    m = re.search(r"let(\w+)=" + P + r"get_custom_rendezvous_server\(custom\);if!\1\.is_empty\(\)\{", k)
    kp = compatto(y[2])
    g = re.search(r"if!" + P + r"PROD_RENDEZVOUS_SERVER\.read\(\)\.unwrap\(\)\.is_empty\(\)\{return" + P +
                  r"PROD_RENDEZVOUS_SERVER\.read\(\)\.unwrap\(\)\.clone\(\);?\}", kp)
    esito(("admin.rustdesk.com" not in k or (m and k.count("admin.rustdesk.com") == 1
                                           and k.endswith('"https://admin.rustdesk.com".to_owned()')))
          and g and in_testa(kp, g.start()),
          "il ripiego admin.rustdesk.com di get_api_server_ vale solo senza server: prima c'e' PROD_RENDEZVOUS_SERVER",
          "get_api_server_ o get_custom_rendezvous_server cambiate: il ripiego admin.rustdesk.com potrebbe "
          "valere anche col nostro server, rileggere  [%s:%d]" % (C, x[0]))

HOST = re.compile(r"(?i)(?<![\w.-])((?!www\.)[a-z0-9-]+(?:\.[a-z0-9-]+)*\.rustdesk\.com)(?![\w-])")
TEST = re.compile(r"#\[cfg\(test\)\]\s*(?:pub(?:\([^)]*\))?\s+)?mod\s+\w+\s*\{")
NOTI = {(L, "version_check_request", "api.rustdesk.com"), (C, "get_api_server_", "admin.rustdesk.com")}
male = []
for f in sorted(TESTI):
    if not re.search(r"(?i)[a-z0-9-]\.rustdesk\.com", TESTI[f]):
        continue
    cod, mas, fns = analisi(f)
    test = [(m.start(), chiudi(mas, m.end() - 1)) for m in TEST.finditer(mas)]
    for m in HOST.finditer(cod):
        p = m.start()
        if not any(a <= p < b for a, b in test) and (f, dentro(fns, p), m.group(1).lower()) not in NOTI:
            male.append("%s:%d (%s)" % (f, riga(cod, p), m.group(1)))
dart = 0
for d, sotto, nomi in os.walk("flutter/lib"):       # il Dart fa anche chiamate http sue
    sotto.sort()
    for f in sorted(x for x in nomi if x.endswith(".dart")):
        dart += 1
        with open(os.path.join(d, f), encoding="utf-8", errors="replace") as fh:
            for n, r in enumerate(fh, 1):
                if not r.lstrip().startswith("//"):
                    male += ["%s:%d (%s)" % (os.path.join(d, f), n, h) for h in HOST.findall(r)]
if not dart:
    male.append("flutter/lib senza file .dart, codice Dart non controllato")
esito(not male, "nessun altro host *.rustdesk.com nel codice Rust e Dart: solo api (version_check_request) e admin (ripiego)",
      "host RustDesk nuovo o spostato nel codice Rust o Dart, in " + ", ".join(male) +
      ": se il client lo contatta da solo va spento, altrimenti rileggere e aggiornare questo controllo")
PY
) || esito_sil="${esito_sil:-}"$'\nERRORE\t'"controllo del silenzio verso RustDesk non eseguito: python3 terminato con errore"
[ -n "$esito_sil" ] || esito_sil=$'ERRORE\t'"controllo del silenzio verso RustDesk senza esito"
while IFS=$'\t' read -r tipo msg; do
  [ -n "$tipo$msg" ] || continue
  if [ "$tipo" = ok ]; then ok "$msg"; else errore "$msg"; fi
done <<<"$esito_sil"

# --- 11. Il token dell'account fuori dai messaggi di rendezvous -----------------
# REM-2026-001. Il campo token di PunchHoleRequest e RequestRelay portava il
# token dell'account del tecnico, cioe' la credenziale che apre anche
# /api/admin/* dell'API; RequestRelay hbbs lo inoltra al PC controllato. Upstream
# quei campi li riempie (token: token.to_owned()): a un merge la riga torna
# indietro senza conflitti se il contesto intorno cambia, e nessun test la vede.
# Si cercano tutte le costruzioni dei due messaggi in src/, non solo le due di
# client.rs, cosi' un mittente nuovo non sfugge. Un campo token assente va bene
# (esce vuoto lo stesso): e' il caso delle due RequestRelay dirette a hbbr,
# client.rs create_relay e server.rs create_relay_connection_, che il token non
# lo hanno mai scritto. Un campo token scritto deve valere Default::default(),
# e i campi scritti devono restare i nostri due: se la riga esplicita sparisce
# il comportamento resta giusto, ma sparisce anche il segnale che al merge dopo
# impedisce di rimetterci dentro il token senza accorgersene.
CLI=src/client.rs
esito_token=$(python3 - <<'PY'
import os, re

MESSAGGI = ("PunchHoleRequest", "RequestRelay")
ATTESO = "Default::default()"
male = []
visti = {m: 0 for m in MESSAGGI}
espliciti = []

sorgenti = []
for d, sotto, nomi in os.walk("src"):
    sotto.sort()
    sorgenti += [os.path.join(d, f) for f in sorted(nomi) if f.endswith(".rs")]
if not sorgenti:
    print("src senza file .rs: costruzione dei messaggi di rendezvous non controllata")
    raise SystemExit

for percorso in sorgenti:
    with open(percorso, encoding="utf-8", errors="replace") as fh:
        testo = fh.read()
    for nome in MESSAGGI:
        for m in re.finditer(r"\b%s\s*\{" % nome, testo):
            i, liv = m.end(), 1
            while i < len(testo) and liv:
                liv += {"{": 1, "}": -1}.get(testo[i], 0)
                i += 1
            corpo = testo[m.end():i - 1]
            visti[nome] += 1
            dove = "%s:%d (%s)" % (percorso, testo.count("\n", 0, m.start()) + 1, nome)
            # Le righe di solo commento non contano: il campo dev'esserci davvero.
            campo = [r for r in corpo.splitlines()
                     if not r.lstrip().startswith("//") and re.match(r"\s*token\s*:", r)]
            if not campo:
                continue
            if len(campo) > 1:
                male.append("%s: campo token scritto %d volte" % (dove, len(campo)))
                continue
            valore = campo[0].split(":", 1)[1].strip().rstrip(",").strip()
            if valore != ATTESO:
                male.append("%s: il campo token vale '%s' e non %s"
                            % (dove, valore, ATTESO))
            else:
                espliciti.append((percorso, nome))

mancanti = [n for n in MESSAGGI if not visti[n]]
if mancanti:
    male.append("nessuna costruzione di " + " ne' di ".join(mancanti) +
                " trovata in src/: il controllo non sta guardando niente")
elif not male and sorted(espliciti) != sorted([("src/client.rs", n) for n in MESSAGGI]):
    trovati = ", ".join("%s (%s)" % c for c in sorted(espliciti)) or "nessuno"
    male.append("i campi token scritti a " + ATTESO + " sono " + trovati +
                ", attesi uno per messaggio in src/client.rs (le due righe di "
                "REM-2026-001): rileggere e aggiornare questo controllo")
for r in male:
    print(r)
PY
) || esito_token="${esito_token:-}"$'\n'"controllo del token nei messaggi di rendezvous non eseguito: python3 terminato con errore"
if [ -z "$esito_token" ]; then
  ok "il token dell'account non entra in PunchHoleRequest ne' in RequestRelay (REM-2026-001)"
else
  while IFS= read -r r; do
    [ -n "$r" ] && errore "$r: uscirebbe il token dell'account del tecnico, che apre anche /api/admin/* dell'API, e RequestRelay hbbs lo inoltra al PC controllato (REM-2026-001)"
  done <<<"$esito_token"
fi
# Fino a remotek-1.4.9-1 qui si controllava che le due guardie
# !key.is_empty() && !token.is_empty() di secure_tcp restassero, nell'idea che
# cifrassero lo scambio col server. Era sbagliato: l'hbbs ufficiale non fa lo
# scambio di chiavi su TCP, e con quelle guardie il tecnico autenticato non si
# collegava (collaudo del 2026-09-30, caso 19). Da remotek-1.4.9-2 le guardie
# sono commentate e la sezione 17 controlla che non tornino.

# --- 12. Un permesso bloccato non lo riaccende un messaggio di rendezvous -------
# PunchHole, RequestRelay e FetchLocalAddr portano un bitmap ControlPermissions
# che upstream fa vincere sulla chiave locale: Connection::permission() guarda
# prima il bitmap e chiama is_permission_enabled_locally() (cioe' access-mode
# piu' la chiave enable-*) solo se il bitmap non risponde. Il bitmap puo' dire
# "enable" e arriva da messaggi ricevuti, senza firma e senza verifica del
# mittente (src/rendezvous_mediator.rs, socket UDP in bind e non connect):
# senza guardia videocamera, registrazione e modalita' privacy si riaccendono
# senza che nessuna delle sei chiavi di OVERWRITE_SETTINGS venga letta, e la
# finestra di accettazione mostra il permesso gia' concesso. La guardia lascia
# restringere e non allargare: per una chiave bloccata nel binario vale l'AND
# fra il bitmap e il valore locale. Sono poche righe dentro una funzione
# upstream, quindi a un merge tornano indietro senza conflitti e nessun test
# le vede; il controllo pretende il testo esatto, spazi e a capo a parte.
CONN=src/server/connection.rs
esito_perm=$(CONN="$CONN" python3 - <<'PY'
import os, re

percorso = os.environ["CONN"]
try:
    with open(percorso, encoding="utf-8", errors="replace") as fh:
        testo = fh.read()
except OSError as e:
    print("%s non leggibile (%s): la guardia dei permessi non e' controllata" % (percorso, e))
    raise SystemExit

firme = list(re.finditer(r"\bfn permission\s*\(", testo))
if len(firme) != 1:
    print("in %s le definizioni di 'fn permission(' sono %d, attesa 1: "
          "il controllo non sta guardando niente" % (percorso, len(firme)))
    raise SystemExit

# Corpo della funzione: dalla graffa che apre fino a quella che chiude.
i = testo.index("{", firme[0].end())
j, liv = i + 1, 1
while j < len(testo) and liv:
    liv += {"{": 1, "}": -1}.get(testo[j], 0)
    j += 1
corpo = testo[i + 1:j - 1]
# Via i commenti di riga (il nostro perche' e' un commento: non deve reggere
# il controllo) e poi tutti gli spazi a uno solo.
senza_commenti = "\n".join(r for r in corpo.splitlines() if not r.lstrip().startswith("//"))
piatto = re.sub(r"\s+", " ", senza_commenti).strip()

GUARDIA = ("if crate::ui_interface::is_option_fixed(enable_prefix_option) { "
           "return enabled && Self::is_permission_enabled_locally(enable_prefix_option); }")
NUDO = "return enabled;"
RIPIEGO = "Self::is_permission_enabled_locally(enable_prefix_option)"

male = []
if "crate::get_control_permission(" not in piatto:
    male.append("Connection::permission() non legge piu' crate::get_control_permission: "
                "il bitmap dei permessi e' cambiato di posto, rileggere questa sezione")
if GUARDIA not in piatto:
    male.append("Connection::permission() non ha piu' la guardia esatta "
                "'%s'" % GUARDIA)
elif NUDO in piatto and piatto.index(GUARDIA) > piatto.index(NUDO):
    male.append("in Connection::permission() la guardia viene dopo '%s': "
                "il bitmap ritorna prima che si guardi la chiave locale" % NUDO)
if piatto.count(NUDO) != 1:
    male.append("in Connection::permission() le righe '%s' sono %d, attesa 1: "
                "rileggere la funzione" % (NUDO, piatto.count(NUDO)))
if not piatto.rstrip().endswith(RIPIEGO):
    male.append("Connection::permission() non finisce piu' con il ripiego locale "
                "'%s': senza, una chiave non bloccata non legge piu' access-mode "
                "ne' enable-*" % RIPIEGO)
for r in male:
    print(r)
PY
) || esito_perm="${esito_perm:-}"$'\n'"controllo della guardia dei permessi non eseguito: python3 terminato con errore"
if [ -z "$esito_perm" ]; then
  ok 'un permesso bloccato in OVERWRITE_SETTINGS non lo riaccende il bitmap dei messaggi di rendezvous'
else
  while IFS= read -r r; do
    [ -n "$r" ] && errore "$r: un messaggio di rendezvous con il bit a \"enable\" riaccenderebbe videocamera, registrazione o modalita' privacy senza leggere nessuna delle sei chiavi bloccate  [$CONN]"
  done <<<"$esito_perm"
fi

# La guardia ha due operandi e tutti e due sono codice upstream che non
# modifichiamo: crate::ui_interface::is_option_fixed (qui sotto) e
# Self::is_permission_enabled_locally (in fondo alla sezione). Di quest'ultima
# il controllo qui sopra pretende solo il NOME -- dentro il testo della guardia
# e come ultima riga di permission() -- quindi i due blocchi che seguono ne
# tengono fermo il corpo. Primo operando: is_option_fixed. Se un merge ne
# cambia il corpo -- per
# esempio restringendolo a una sola delle tre mappe OVERWRITE, o spostando le
# statiche -- la guardia torna un "return enabled;" mascherato e il controllo
# qui sopra resta verde, perche' legge solo src/server/connection.rs. REMOTEK.md
# elenca src/ui_interface.rs per il filtro delle lingue, quindi un conflitto su
# quella riga non porta nessuno a rileggere questa funzione trenta righe prima.
# Si pretende: una sola definizione, e il corpo che guarda ancora
# OVERWRITE_SETTINGS (spazi e a capo non contano).
UI=src/ui_interface.rs
esito_fixed=$(UI="$UI" python3 - <<'PY'
import os, re

percorso = os.environ["UI"]
try:
    with open(percorso, encoding="utf-8", errors="replace") as fh:
        testo = fh.read()
except OSError as e:
    print("%s non leggibile (%s): is_option_fixed non e' controllata" % (percorso, e))
    raise SystemExit

firme = list(re.finditer(r"\bfn is_option_fixed\s*\(", testo))
if len(firme) != 1:
    print("in %s le definizioni di 'fn is_option_fixed(' sono %d, attesa 1: "
          "il controllo non sta guardando niente" % (percorso, len(firme)))
    raise SystemExit

i = testo.index("{", firme[0].end())
j, liv = i + 1, 1
while j < len(testo) and liv:
    liv += {"{": 1, "}": -1}.get(testo[j], 0)
    j += 1
corpo = testo[i + 1:j - 1]
senza_commenti = "\n".join(r for r in corpo.splitlines() if not r.lstrip().startswith("//"))
compatto = re.sub(r"\s+", "", senza_commenti)

ATTESO = "config::OVERWRITE_SETTINGS.read().unwrap().contains_key(key)"
if ATTESO not in compatto:
    print("il corpo di is_option_fixed in %s non contiene piu' '%s'" % (percorso, ATTESO))
PY
) || esito_fixed="${esito_fixed:-}"$'\n'"controllo di is_option_fixed non eseguito: python3 terminato con errore"
if [ -z "$esito_fixed" ]; then
  ok 'is_option_fixed guarda ancora OVERWRITE_SETTINGS: la guardia dei permessi restringe davvero'
else
  while IFS= read -r r; do
    [ -n "$r" ] && errore "$r: la guardia di Connection::permission non restringerebbe piu' niente e il controllo qui sopra resterebbe verde  [$UI]"
  done <<<"$esito_fixed"
fi

# Secondo operando: Self::is_permission_enabled_locally, nello stesso file di
# permission(). Non e' solo meta' dell'AND: e' anche l'unica riga che legge
# access-mode e la chiave enable-* per tutte e dodici le voci quando il bitmap
# non risponde, cioe' il percorso normale, quello senza nessun messaggio che
# porti permessi. Il nostro diff su questo file e' di 9 righe, tutte la guardia
# (git diff 1.4.9 HEAD -- src/server/connection.rs), quindi questa funzione
# arriva dal prossimo merge upstream intatta e senza conflitto: se il suo corpo
# cambia -- un ramo nuovo davanti, il corto-circuito allargato oltre "full" --
# la guardia resta scritta identica, i controlli qui sopra restano verdi e
# cambia solo il risultato, sia dentro l'AND sia sul percorso senza bitmap.
# Si pretende: una sola definizione, e il corpo che legge ancora access-mode,
# esce ancora prima su "full"/"view" e finisce ancora su config::option2bool
# con la chiave enable-*. Spazi e a capo non contano, come per is_option_fixed.
esito_locale=$(CONN="$CONN" python3 - <<'PY'
import os, re

percorso = os.environ["CONN"]
try:
    with open(percorso, encoding="utf-8", errors="replace") as fh:
        testo = fh.read()
except OSError as e:
    print("%s non leggibile (%s): is_permission_enabled_locally non e' controllata" % (percorso, e))
    raise SystemExit

firme = list(re.finditer(r"\bfn is_permission_enabled_locally\s*\(", testo))
if len(firme) != 1:
    print("in %s le definizioni di 'fn is_permission_enabled_locally(' sono %d, attesa 1: "
          "il controllo non sta guardando niente" % (percorso, len(firme)))
    raise SystemExit

i = testo.index("{", firme[0].end())
j, liv = i + 1, 1
while j < len(testo) and liv:
    liv += {"{": 1, "}": -1}.get(testo[j], 0)
    j += 1
corpo = testo[i + 1:j - 1]
senza_commenti = "\n".join(r for r in corpo.splitlines() if not r.lstrip().startswith("//"))
compatto = re.sub(r"\s+", "", senza_commenti)

ATTESI = [
    ('Config::get_option("access-mode")',
     "non legge piu' access-mode"),
    ('ifaccess_mode=="full"{returntrue;}elseifaccess_mode=="view"{returnfalse;}',
     "non esce piu' prima su access-mode \"full\"/\"view\", oppure il corto-circuito e' cambiato"),
    ('config::option2bool(enable_prefix_option,&Config::get_option(enable_prefix_option)',
     "non finisce piu' su config::option2bool con la chiave enable-*"),
]
for atteso, perche in ATTESI:
    if atteso not in compatto:
        print("il corpo di is_permission_enabled_locally in %s %s (atteso '%s')"
              % (percorso, perche, atteso))
PY
) || esito_locale="${esito_locale:-}"$'\n'"controllo di is_permission_enabled_locally non eseguito: python3 terminato con errore"
if [ -z "$esito_locale" ]; then
  ok "is_permission_enabled_locally legge ancora access-mode e la chiave enable-*: il secondo operando della guardia e il ripiego di tutte e dodici le chiavi sono quelli su cui si e' ragionato"
else
  while IFS= read -r r; do
    [ -n "$r" ] && errore "$r: rileggere insieme la guardia di Connection::permission e ADR-0017 prima di toccare questa sezione, non correggerla a naso: cambia sia il secondo operando dell'AND sia il percorso senza bitmap, cioe' quello normale  [$CONN]"
  done <<<"$esito_locale"
fi

# --- 13. Il changelog cita l'hbb_common che l'exe porta con se' ----------------
# Le righe dei default nel changelog chiudono con lo sha di hbb_common: e' il
# puntatore con cui si lega l'eseguibile consegnato ai sorgenti dei suoi valori
# di fabbrica. A ogni bump del submodule quel puntatore scade in silenzio, ed e'
# gia' successo. Il changelog lo cita in piu' punti, quindi non basta che lo sha
# del submodule compaia da qualche parte: bastava una riga aggiornata e le altre
# restavano scadute con il controllo verde, che e' il difetto che questa sezione
# deve impedire. Si pretende quindi che OGNI sha citato come ``hbb_common `...` ``
# nella sezione "Non rilasciato" sia un prefisso del gitlink, e che il gitlink
# sia citato almeno una volta. Le sezioni delle versioni rilasciate citano
# l'hbb_common che quell'exe porta con se' e non si riscrivono: dal primo bump
# dopo un rilascio (remotek-1.4.9-3) non coincidono piu' col gitlink. La
# convenzione ("e' il commit del submodule dell'exe di quella versione, non
# quello che introdusse il cambiamento") e' scritta in testa al changelog: se un
# giorno si vuole citare anche il commit di origine, prima si cambia quella e
# poi questa sezione.
SUB=libs/hbb_common
sha_sub=$(git ls-tree HEAD "$SUB" | awk '$2 == "commit" { print $3 }')
if [ -z "$sha_sub" ]; then
  errore "git ls-tree non da' lo sha del submodule $SUB: il puntatore del changelog a hbb_common non e' controllato  [$SUB]"
else
  esito_sha=$(SHA="$sha_sub" python3 - <<'PY'
import os, re

sha = os.environ["SHA"].strip().lower()
percorso = "CHANGELOG-REMOTEK.md"
try:
    with open(percorso, encoding="utf-8", errors="replace") as fh:
        testo = fh.read()
except OSError as e:
    print("%s non leggibile (%s): il puntatore a hbb_common non e' controllato" % (percorso, e))
    raise SystemExit

# "hbb_common `2b42505`" e non "`libs/hbb_common` dal fork": dopo il nome ci
# vuole almeno uno spazio, poi lo sha fra apici inversi.
cita = re.compile(r"hbb_common\s+`([0-9a-fA-F]{7,40})`")
citazioni = cita.findall(testo)
if not any(sha.startswith(c.lower()) for c in citazioni):
    print("%s non cita lo sha di hbb_common del submodule (%s): manca il puntatore "
          "con cui si lega l'eseguibile consegnato ai sorgenti dei suoi valori "
          "di fabbrica" % (percorso, sha[:7]))

m = re.search(r"^## \[Non rilasciato\]\s*$(.*?)(?=^## \[|\Z)", testo, re.M | re.S)
if not m:
    print("%s: manca la sezione \"## [Non rilasciato]\"" % percorso)
    raise SystemExit
scadute = sorted({c for c in cita.findall(m.group(1)) if not sha.startswith(c.lower())})
if scadute:
    print("%s cita in \"Non rilasciato\" %d sha di hbb_common che non sono quello del submodule (%s): %s"
          % (percorso, len(scadute), sha[:7], ", ".join(scadute)))
PY
) || esito_sha="${esito_sha:-}"$'\n'"controllo del puntatore a hbb_common non eseguito: python3 terminato con errore"
  if [ -z "$esito_sha" ]; then
    ok "CHANGELOG-REMOTEK.md cita l'hbb_common del submodule (${sha_sub:0:7}) e in \"Non rilasciato\" nessun altro"
  else
    while IFS= read -r r; do
      [ -n "$r" ] && errore "$r: chi lega l'exe consegnato ai sorgenti dei default leggerebbe uno sha scaduto  [CHANGELOG-REMOTEK.md]"
    done <<<"$esito_sha"
  fi
fi

# --- 14. Il riquadro della home e i comandi lasciati senza effetto -------------
# Due cose che il cliente vede appena apre il programma e che un merge upstream
# riporta indietro senza conflitti: sono poche righe dentro widget upstream e
# nessun test le guarda. Il collaudo del 2026-09-20 le ha trovate tutte e due.
#
# (a) Il riquadro degli avvisi della home (invito a installare, installazione di
#     versione precedente, errori di sistema) deve restare a tinta piena
#     MyTheme.accent. Il gradiente magenta/salmone di RustDesk dava al testo
#     bianco che il riquadro contiene 3,66:1 e 2,78:1, sotto il 4,5:1 di WCAG
#     AA, ed era l'elemento piu' vistoso della prima schermata con i colori
#     scritti a mano fuori dal marchio (ADR-0004); gli altri letterali dello
#     stesso file (il grigio #DDDDDD delle iconcine della password, le spunte
#     del dialogo della password, borderColor) restano upstream, sempre per
#     ADR-0004.
#     Si guarda DENTRO buildInstallCard, non il file: la stringa
#     "BoxDecoration(color: MyTheme.accent)" sta anche nella barretta di
#     accento accanto alla password, quindi cercarla nel file sarebbe verde
#     anche con il riquadro tornato magenta. E si pretende che dentro quel
#     corpo non ci sia nessun gradiente e nessun colore scritto a mano, in
#     qualunque forma (Color.fromARGB, Color(0x...)): un merge upstream puo'
#     riportare gli stessi colori in esadecimale o su piu' righe, e un
#     controllo legato ai due letterali esatti non se ne accorgerebbe.
DHP=flutter/lib/desktop/pages/desktop_home_page.dart
esito_riquadro=$(python3 - <<'PY'
import re

DHP = "flutter/lib/desktop/pages/desktop_home_page.dart"
guai = []
try:
    with open(DHP, encoding="utf-8", errors="replace") as fh:
        testo = fh.read()
except OSError as e:
    print("%s non leggibile (%s): il riquadro degli avvisi non e' controllato"
          % (DHP, e))
    raise SystemExit(0)

# I nostri "perche'" sono commenti: non devono reggere il controllo.
testo = "\n".join(r for r in testo.splitlines() if not r.lstrip().startswith("//"))

def corpo_di(testo, inizio):
    # Dalla parentesi dei parametri (che contiene a sua volta le graffe dei
    # parametri con nome) al } che chiude il corpo della funzione.
    prof, i, fine_par = 0, inizio, -1
    while i < len(testo):
        if testo[i] == "(":
            prof += 1
        elif testo[i] == ")":
            prof -= 1
            if prof == 0:
                fine_par = i
                break
        i += 1
    if fine_par < 0:
        return None
    apre = testo.find("{", fine_par)
    if apre < 0:
        return None
    prof, i = 0, apre
    while i < len(testo):
        if testo[i] == "{":
            prof += 1
        elif testo[i] == "}":
            prof -= 1
            if prof == 0:
                return testo[apre:i]
        i += 1
    return None


firme = [m.end() - 1 for m in re.finditer(r"\bWidget buildInstallCard\(", testo)]
if len(firme) != 1:
    guai.append("%s: le definizioni di buildInstallCard() sono %d, attesa 1"
                % (DHP, len(firme)))
else:
    corpo = corpo_di(testo, firme[0])
    if corpo is None:
        guai.append("%s: il corpo di buildInstallCard() non si delimita" % DHP)
    else:
        if not re.search(r"decoration:\s*(?:const\s+)?BoxDecoration\(\s*"
                         r"color:\s*MyTheme\.accent\s*,?\s*\)", corpo):
            guai.append("%s: il riquadro degli avvisi della home non e' piu' a "
                        "tinta piena MyTheme.accent" % DHP)
        for regola, che in ((r"\bgradient\s*:", "un gradiente"),
                            (r"Color\.fromARGB\(", "un Color.fromARGB(...)"),
                            (r"Color\(0x", "un Color(0x...)")):
            if re.search(regola, corpo):
                guai.append("%s: dentro buildInstallCard() c'e' %s, cioe' un "
                            "colore fuori dal marchio" % (DHP, che))

print("\n".join(guai))
PY
) || esito_riquadro="${esito_riquadro:-}"$'\n'"controllo del riquadro della home non eseguito: python3 terminato con errore"
if [ -z "$esito_riquadro" ]; then
  ok 'il riquadro degli avvisi della home prende il colore dal marchio (tinta piena MyTheme.accent dentro buildInstallCard, nessun colore scritto a mano)'
else
  while IFS= read -r r; do
    [ -n "$r" ] && errore "$r: la prima schermata che vede il cliente torna fuori dal marchio (ADR-0004)"
  done <<<"$esito_riquadro"
fi
non_contiene "$DHP" 'Color\.fromARGB\(255, ?226, ?66, ?188\)|Color\.fromARGB\(255, ?244, ?114, ?124\)' \
  'il gradiente magenta/salmone di RustDesk non e'"'"' tornato nella home'
#
# (b) I due comandi che le chiavi bloccate hanno lasciato senza effetto non si
#     devono mostrare: la scheda 2FA di Impostazioni > Sicurezza (chiave "2fa"
#     bloccata vuota, ADR-0016) e "Visualizza telecamera" in tutti e tre i punti
#     che la offrono (enable-camera bloccata a N: il PC controllato risponde
#     sempre "No permission of viewing camera", per giunta non tradotto). Si
#     contano i punti, non si cerca solo la guardia: una voce che torna
#     scoperta -- per esempio una sottoclasse di BasePeerCard aggiunta da
#     upstream -- non si nota finche' non la clicca un cliente.
esito_vuoti=$(python3 - <<'PY'
import re

def senza_commenti(percorso):
    with open(percorso, encoding="utf-8", errors="replace") as fh:
        testo = fh.read()
    # I nostri "perche'" sono commenti: non devono reggere il controllo.
    return "\n".join(r for r in testo.splitlines() if not r.lstrip().startswith("//"))

guai = []
letti = {}
PERCORSI = (
    "flutter/lib/common.dart",
    "flutter/lib/common/widgets/peer_card.dart",
    "flutter/lib/common/widgets/toolbar.dart",
    "flutter/lib/desktop/pages/connection_page.dart",
    "flutter/lib/desktop/pages/desktop_setting_page.dart",
)
for p in PERCORSI:
    try:
        letti[p] = senza_commenti(p)
    except OSError as e:
        guai.append("%s non leggibile (%s): i comandi senza effetto non sono controllati" % (p, e))

# La condizione della videocamera sta in un solo posto ed e' "bloccata E
# spenta": con il solo is_option_fixed la voce resterebbe nascosta anche a un
# cliente a cui un custom.txt firmato riapre la videocamera.
CAM = "flutter/lib/common.dart"
if CAM in letti:
    testo = letti[CAM]
    if len(re.findall(r"bool isViewCameraFixedOff\(\)", testo)) != 1:
        guai.append("%s: le definizioni di isViewCameraFixedOff() non sono una" % CAM)
    elif not re.search(r"isOptionFixed\(kOptionEnableCamera\)\s*&&\s*"
                       r"!mainGetBoolOptionSync\(kOptionEnableCamera\)", testo):
        guai.append('%s: isViewCameraFixedOff() non e\' piu\' "bloccata E spenta": '
                    "o non nasconde piu' la voce, o la nasconde anche dove un "
                    "custom.txt firmato ha riaperto la videocamera" % CAM)

# Ogni punto che offre "Visualizza telecamera" ha la sua guardia.
PUNTI = (
    ("flutter/lib/common/widgets/peer_card.dart", 5,
     r"_viewCameraAction\(context\)",
     r"if \(!isViewCameraFixedOff\(\)\)\s*_viewCameraAction\(context\)"),
    ("flutter/lib/desktop/pages/connection_page.dart", 1,
     r"isViewCamera: true",
     r"if \(!isViewCameraFixedOff\(\)\)\s*\(\s*'View camera'"),
    ("flutter/lib/common/widgets/toolbar.dart", 1,
     r"isViewCamera: true",
     r"if \(!isViewCameraFixedOff\(\)\)\s*\{\s*v\.add\("),
)
for percorso, attesi, offerta, guardia in PUNTI:
    if percorso not in letti:
        continue
    n_offerte = len(re.findall(offerta, letti[percorso]))
    n_guardie = len(re.findall(guardia, letti[percorso]))
    if n_offerte != attesi or n_guardie != attesi:
        guai.append("%s: punti che aprono la videocamera %d, di cui con la "
                    "guardia isViewCameraFixedOff() %d, attesi %d e %d"
                    % (percorso, n_offerte, n_guardie, attesi, attesi))

# La scheda 2FA: una sola, e solo dietro la guardia.
SET = "flutter/lib/desktop/pages/desktop_setting_page.dart"
if SET in letti:
    testo = letti[SET]
    schede = len(re.findall(r"_Card\(title: '2FA'", testo))
    guardate = len(re.findall(r"if \(!_is2faFixedOff\)\s*_Card\(title: '2FA'", testo))
    if schede != 1 or guardate != 1:
        guai.append("%s: le schede 2FA sono %d e quelle dietro la guardia %d, "
                    "attesa 1 e 1" % (SET, schede, guardate))
    if not re.search(r"isOptionFixed\('2fa'\)\s*&&\s*!bind\.mainHasValid2FaSync\(\)", testo):
        guai.append('%s: _is2faFixedOff non e\' piu\' "bloccata E nessuna 2FA valida"' % SET)

print("\n".join(guai))
PY
) || esito_vuoti="${esito_vuoti:-}"$'\n'"controllo dei comandi senza effetto non eseguito: python3 terminato con errore"
if [ -z "$esito_vuoti" ]; then
  ok 'i comandi che le chiavi bloccate lasciano senza effetto non si mostrano (scheda 2FA, "Visualizza telecamera" nei tre punti che la offrono)'
else
  while IFS= read -r r; do
    [ -n "$r" ] && errore "$r: tornerebbe visibile un comando che non puo' funzionare (l'interruttore 2FA fallisce in silenzio, \"Visualizza telecamera\" con un messaggio in inglese non tradotto)"
  done <<<"$esito_vuoti"
fi

# --- 15. La frase della home segue la condizione della password ----------------
# La home promette quello che il binario fa, e lo promette seguendo la stessa
# condizione: i tre casi di approve_mode()
# (libs/hbb_common/src/password_security.rs -- "password", "click", tutto il
# resto -> ApproveMode::Both). Con ApproveMode::Click il PC controllato non
# legge nessuna password e risponde LOGIN_MSG_NO_PASSWORD_ACCESS
# (src/server/connection.rs, primo operando del ramo di rifiuto), e il riquadro
# sotto la frase mostra un trattino. Al collaudo del 2026-09-20 la frase
# upstream chiedeva comunque "l'ID e la password indicati qui sotto": e' il
# difetto che questa sezione deve impedire di riavere a un merge, visto che
# sono poche righe dentro un widget upstream e nessun test le guarda.
#
# Si controllano cinque cose, perche' ognuna riporterebbe la bugia da sola:
# (a) dentro buildTip la frase e' scelta dal valore vero di approve-mode fra le
#     tre chiavi nostre, e desk_tip non e' piu' la costante di quel punto. Il
#     valore si legge con mainGetOptionSync e non da ServerModel.approveMode:
#     quella copia parte da "" e "" e' anche un valore vero (ApproveMode::Both,
#     la voce "in tutti e due i modi" della combo di Impostazioni), quindi dal
#     modello "non ancora letto" e "Both" non si distinguono;
# (b) la frase sta dentro un Consumer<ServerModel>: buildTip viene costruita
#     una volta sola da buildLeftPane e senza il Consumer resterebbe quella del
#     primo disegno, mentre approve-mode puo' cambiare mentre la home e' aperta;
# (c) in server_model.dart il trattino segue ancora _approveMode == 'click':
#     e' l'altra meta' della stessa verita' e se upstream la cambia le due
#     divergono di nuovo (il trattino non e' la condizione della frase -- lo
#     mostra anche a servizio fermo e con la sola password permanente -- ma se
#     smettesse di seguire 'click' andrebbe riletto tutto il punto);
# (d) le tre chiavi, e remotek_una_sessione della tray (src/tray.rs), esistono
#     e non sono vuote in it.rs e in en.rs: src/lang.rs
#     per una chiave mancante o vuota ripiega su en::T e poi stampa il NOME
#     della chiave. Sul lab non si compila e non si apre la finestra: questo
#     controllo e' l'unico posto in cui quell'errore si vede, ed e' anche la
#     rete se qualcuno esegue res/lang.py, che rigenera it.rs da template.rs e
#     porterebbe via le chiavi di prodotto (vedi REMOTEK.md);
# (e) BUILTIN_SETTINGS non forza allow-logon-screen-password: con quella chiave
#     a "Y" e lo schermo bloccato il ramo di rifiuto di connection.rs non
#     scatta nemmeno in modo click (src/server/connection.rs:2681-2687) e la
#     frase "la connessione parte solo dopo che l'avete accettata" direbbe il
#     falso. Oggi la mappa e' vuota; se un giorno la si accende, la frase della
#     home va riletta insieme a quella chiave.
esito_frase=$(python3 - <<'PY'
import re

DHP = "flutter/lib/desktop/pages/desktop_home_page.dart"
SM = "flutter/lib/models/server_model.dart"
CFG = "libs/hbb_common/src/config.rs"
CHIAVI = ("remotek_desk_tip_click", "remotek_desk_tip_password",
          "remotek_desk_tip_both")
LINGUE = (("src/lang/it.rs", "italiano"),
          ("src/lang/en.rs", "inglese, ripiego di tutte le altre lingue"))

PROMESSA = "la home tornerebbe a promettere al cliente una password che non esiste"
NOME = ("la home (o la tray) mostrerebbe la frase inglese, o il nome della "
        "chiave se manca anche in en.rs")
CLIC = ("la frase della home prometterebbe un'accettazione che il binario non "
        "chiede")

guai = []


def guaio(testo, conseguenza):
    guai.append("%s: %s" % (testo, conseguenza))


def senza_commenti(percorso):
    with open(percorso, encoding="utf-8", errors="replace") as fh:
        testo = fh.read()
    # I nostri "perche'" sono commenti: non devono reggere il controllo.
    return "\n".join(r for r in testo.splitlines() if not r.lstrip().startswith("//"))


def corpo(percorso, firma, conseguenza):
    try:
        testo = senza_commenti(percorso)
    except OSError as e:
        guaio("%s non leggibile (%s): la frase della home non e' controllata"
              % (percorso, e), conseguenza)
        return None
    trovati = re.findall(r"^  %s \{\n(.*?)^  \}$" % firma, testo, re.M | re.S)
    if len(trovati) != 1:
        guaio("%s: le definizioni di %s sono %d, attesa 1: rileggere il punto"
              % (percorso, firma, len(trovati)), conseguenza)
        return None
    return trovati[0]

# (a) e (b): buildTip.
c = corpo(DHP, r"buildTip\(BuildContext context\)", PROMESSA)
if c is not None:
    letto = re.search(r"final approveMode =\s*"
                      r"bind\.mainGetOptionSync\(key: kOptionApproveMode\);", c)
    tre = re.search(r"if \(approveMode == 'click'\) \{\s*"
                    r'tipKey = "%s";\s*\}'
                    r" else if \(approveMode == 'password'\) \{\s*"
                    r'tipKey = "%s";\s*\}'
                    r" else \{\s*"
                    r'tipKey = "%s";\s*\}' % CHIAVI, c)
    if not letto or not tre:
        guaio("%s: dentro buildTip la frase non e' piu' scelta dai tre casi di "
              "approve_mode() (click, password, tutto il resto = Both) letti "
              "con mainGetOptionSync fra %s, %s e %s" % ((DHP,) + CHIAVI),
              PROMESSA)
    if re.search(r'translate\(\s*"desk_tip"\s*\)', c):
        guaio("%s: dentro buildTip e' tornata la costante desk_tip, che "
              "promette una password che con l'accettazione a clic non esiste"
              % DHP, PROMESSA)
    if "Consumer<ServerModel>" not in c:
        guaio("%s: la frase di buildTip non sta piu' dentro un "
              "Consumer<ServerModel>: resterebbe quella del primo disegno"
              % DHP, PROMESSA)

# (c) il trattino.
c = corpo(SM, r"updatePasswordModel\(\) async", PROMESSA)
if c is not None:
    if not re.search(r"_approveMode == 'click'", c) or \
       not re.search(r"_serverPasswd\.text = '-'", c):
        guaio("%s: in updatePasswordModel il trattino non segue piu' "
              "_approveMode == 'click': rileggere la frase della home, che e' "
              "legata alla stessa impostazione" % SM, PROMESSA)

# (d) le quattro chiavi, in tutte e due le lingue che le hanno.
for percorso, che in LINGUE:
    try:
        testo = open(percorso, encoding="utf-8", errors="replace").read()
    except OSError as e:
        guaio("%s non leggibile (%s): le chiavi della frase della home non "
              "sono controllate" % (percorso, e), NOME)
        continue
    # Con le tre della home anche quella della tray (src/tray.rs).
    for chiave in CHIAVI + ("remotek_una_sessione",):
        valori = re.findall(r'\("%s",\s*"([^"]*)"\)' % chiave, testo)
        pieni = [v for v in valori if v.strip()]
        if len(valori) != 1 or not pieni:
            guaio("%s (%s): la chiave %s compare %d volte con un valore non "
                  "vuoto, attesa 1" % (percorso, che, chiave, len(pieni)), NOME)

# (e) allow-logon-screen-password non e' accesa di fabbrica.
try:
    testo = open(CFG, encoding="utf-8", errors="replace").read()
except OSError as e:
    guaio("%s non leggibile (%s): non si sa se allow-logon-screen-password sia "
          "accesa di fabbrica" % (CFG, e), CLIC)
else:
    riga = [r for r in testo.splitlines()
            if "static ref BUILTIN_SETTINGS" in r]
    if len(riga) != 1:
        guaio("%s: le dichiarazioni di BUILTIN_SETTINGS sono %d, attesa 1: "
              "rileggere il punto" % (CFG, len(riga)), CLIC)
    elif "Default::default()" not in riga[0]:
        guaio("%s: BUILTIN_SETTINGS non e' piu' vuota di fabbrica; se contiene "
              "allow-logon-screen-password, in modo click la password torna "
              "utilizzabile a schermo bloccato" % CFG, CLIC)

print("\n".join(guai))
PY
) || esito_frase="${esito_frase:-}"$'\n'"controllo della frase della home non eseguito: python3 terminato con errore"
if [ -z "$esito_frase" ]; then
  ok "la frase della home segue i tre casi di approve_mode(), le quattro chiavi remotek_* ci sono in italiano e in inglese e allow-logon-screen-password non e' accesa di fabbrica"
else
  while IFS= read -r r; do
    [ -n "$r" ] && errore "$r"
  done <<<"$esito_frase"
fi

# --- 16. STUN solo sul server Infinitek ----------------------------------------
# Lo STUN riceve l'IP pubblico dei due PC quando si apre una sessione
# (test_udp_uat e test_ipv6 in src/client.rs, start_ipv6 in
# src/rendezvous_mediator.rs). Le due liste di src/common.rs contengono solo il
# nostro server, una dichiarazione ciascuna: un merge che riporta le liste
# upstream (Google, Cloudflare, Nextcloud) o ne aggiunge una seconda deve
# fermarsi qui. La lista di STUN pubblici di libs/hbb_common/src/webrtc.rs non
# entra nell'eseguibile solo perche' il client non accende la feature webrtc di
# hbb_common: se un merge la accende, quella lista torna viva. Se python3
# fallisce il controllo non e' eseguito ed e' un errore.
esito_stun=$(python3 - <<'PY'
import re

NOSTRO = ["stun.infinitek.it:3478"]
guai = []
testo = open("src/common.rs", encoding="utf-8").read()
for nome in ("STUNS_V4", "STUNS_V6"):
    dich = re.findall(r"static\s+%s\s*:\s*\[&str;\s*(\d+)\]\s*=\s*\[(.*?)\];" % nome,
                      testo, re.S)
    if len(dich) != 1:
        guai.append("src/common.rs: le dichiarazioni di %s sono %d, attesa 1"
                    % (nome, len(dich)))
        continue
    n, corpo = dich[0]
    voci = re.findall(r'"([^"]*)"', corpo)
    if voci != NOSTRO or int(n) != len(NOSTRO):
        guai.append("src/common.rs: %s = %s, atteso %s" % (nome, voci, NOSTRO))
for host in ("stun.l.google.com", "stun.cloudflare.com", "stun.nextcloud.com"):
    if host in testo:
        guai.append("src/common.rs: torna lo STUN di terze parti %s" % host)
for riga in open("Cargo.toml", encoding="utf-8"):
    r = riga.split("#", 1)[0]
    if re.match(r"\s*hbb_common\s*=", r) and "webrtc" in r:
        guai.append("Cargo.toml: la feature webrtc di hbb_common e' accesa, "
                    "tornano gli STUN pubblici di libs/hbb_common/src/webrtc.rs")
    if "hbb_common/webrtc" in r:
        guai.append("Cargo.toml: una feature accende hbb_common/webrtc, "
                    "tornano gli STUN pubblici di libs/hbb_common/src/webrtc.rs")
print("\n".join(guai))
PY
) || esito_stun="${esito_stun:-}"$'\n'"controllo dello STUN non eseguito: python3 terminato con errore"
if [ -z "$esito_stun" ]; then
  ok "STUN solo su stun.infinitek.it:3478 (IPv4 e IPv6) e feature webrtc di hbb_common spenta"
else
  while IFS= read -r r; do
    [ -n "$r" ] && errore "$r"
  done <<<"$esito_stun"
fi

# --- 17. Nessun secure_tcp verso hbbs legato al token --------------------------
# Upstream, solo col token dell'account, il client chiede a hbbs di cifrare lo
# scambio (`if !key.is_empty() && !token.is_empty() { secure_tcp(...) }` in
# _start_inner e request_relay di src/client.rs). L'hbbs ufficiale non fa lo
# scambio di chiavi su TCP (nessun KeyExchange in rustdesk-server 1.1.16): il
# client aspettava e falliva, e un tecnico autenticato all'API non si collegava
# (collaudo del 2026-09-30, caso 19). Da remotek-1.4.9-2 i due blocchi sono
# commentati; un merge che li riporta attivi deve fermarsi qui. Resta
# crate::secure_tcp della connessione HealthCheck, che non porta a nessuna
# sessione. Se python3 fallisce il controllo non e' eseguito ed e' un errore.
esito_secure=$(python3 - <<'PY'
guai = []
for n, riga in enumerate(open("src/client.rs", encoding="utf-8"), 1):
    codice = riga.split("//", 1)[0]
    if "!token.is_empty()" in codice and "key.is_empty()" in codice:
        guai.append("src/client.rs:%d: torna la condizione sul token per secure_tcp" % n)
    if "secure_tcp(&mut socket" in codice:
        guai.append("src/client.rs:%d: torna secure_tcp sulla connessione a hbbs" % n)
print("\n".join(guai))
PY
) || esito_secure="${esito_secure:-}"$'\n'"controllo di secure_tcp non eseguito: python3 terminato con errore"
if [ -z "$esito_secure" ]; then
  ok "nessun secure_tcp verso hbbs legato al token (tecnico autenticato: connessione come da non autenticato)"
else
  while IFS= read -r r; do
    [ -n "$r" ] && errore "$r"
  done <<<"$esito_secure"
fi

# --- 18. Nessun ripiego dall'HTTPS al proxy TCP via hbbs ----------------------
# REM-2026-005: upstream, se una richiesta HTTPS all'API fallisce, la rimanda
# via TCP a hbbs (with_tcp_proxy_fallback in src/common.rs), cifrata solo se il
# primo messaggio e' un KeyExchange, che l'hbbs ufficiale non manda: chi sta in
# mezzo la riceverebbe in chiaro. Da remotek-1.4.9-3 can_fallback_to_raw_tcp
# restituisce false; un merge che riporta la condizione di upstream deve
# fermarsi qui. Se python3 fallisce il controllo non e' eseguito ed e' un errore.
esito_tcp=$(python3 - <<'PY'
import re
testo = open("src/common.rs", encoding="utf-8").read()
m = re.search(r"fn can_fallback_to_raw_tcp\(url: &str\) -> bool \{(.*?)\n\}", testo, re.S)
if not m:
    print("src/common.rs: can_fallback_to_raw_tcp non trovata")
else:
    codice = "\n".join(r.split("//", 1)[0] for r in m.group(1).splitlines())
    if "is_tcp_proxy_api_target" in codice or not re.search(r"^\s*false\s*$", codice, re.M):
        print("src/common.rs: can_fallback_to_raw_tcp non restituisce piu' false, torna il ripiego sul proxy TCP")
PY
) || esito_tcp="${esito_tcp:-}"$'\n'"controllo del proxy TCP non eseguito: python3 terminato con errore"
if [ -z "$esito_tcp" ]; then
  ok "nessun ripiego dall'HTTPS al proxy TCP via hbbs (REM-2026-005)"
else
  while IFS= read -r r; do
    [ -n "$r" ] && errore "$r"
  done <<<"$esito_tcp"
fi

# --- 19. remotek-cli: niente password del PC, mai amministratore ---------------
# ADR-0021, regole 2 e 3 (la Conferma): il CLI entra solo col clic del
# cliente e mai come amministratore. Nel codice di src/remotek/ e di
# src/remotek_cli.rs, fuori dai test: nessun os_login, nessuna variabile
# d'ambiente letta (env::var, env::vars, env::var_os, anche importate con
# `use`, rinominate con `as`, con lo spazio prima di "(" o col turbofish),
# nessuna opzione o file per la
# password (custom.txt compreso), e IS_TERMINAL_ADMIN solo per toglierla
# dall'ambiente (LoginConfigHandler::initialize la legge). I commenti si
# tolgono leggendo il Rust (un "//" dentro una stringa non e' un commento) e
# un #[cfg(test)] esclude solo l'elemento che lo segue, finito col suo blocco
# o col suo ";" (un `use`). La controprova e' controprova-sez19.sh.
esito_cli=$(python3 - <<'PY2'
import glob, re
# Il percorso, non la chiamata: `use std::env::var;` o `use std::env::var as x;`
# seguiti da var(..) o x(..) non hanno piu' "env::" accanto alla chiamata.
VIETATI = re.compile(r"os_login|OSLogin|custom\.txt|\benv\s*::\s*vars?(_os)?\b|\benv\s+as\b|set_var\(|--pass|password_preset|shared_password")
# Codice del PC, non del CLI: il lasciapassare (ADR-0028) arriva in os_login e
# si toglie da li' (sez. 24). Il resto di VIETATI vale anche qui.
OS_LOGIN_DEL_PC = {"src/remotek/lasciapassare.rs"}
SENZA_OS_LOGIN = re.compile(VIETATI.pattern.replace("os_login|OSLogin|", "", 1))
# Codice dell'installazione del PC, non del CLI: nomina custom.txt per
# conservarlo all'aggiornamento (sez. 38), non lo legge. Il resto vale.
CUSTOM_TXT_DEL_PC = {"src/remotek/reinstallazione.rs"}
SENZA_CUSTOM_TXT = re.compile(VIETATI.pattern.replace("custom\\.txt|", "", 1))
assert SENZA_CUSTOM_TXT.pattern != VIETATI.pattern
# Un `use std::env::{..., var, ...};`, anche su piu' righe.
IMPORTA_VAR = re.compile(r"\benv\s*::\s*\{[^}]*\bvars?(_os)?\b")
STRINGA_GREZZA = re.compile(r'b?r(#*)"')

def leggi(testo):
    """Il codice senza commenti, due volte, riga per riga e della stessa
    lunghezza: con le stringhe e con le stringhe in bianco (per graffe e ;)."""
    con, senza = [], []
    i, n = 0, len(testo)
    def stringa(fine_da, chiusura):
        j = testo.find(chiusura, fine_da)
        return n if j < 0 else j + len(chiusura)
    while i < n:
        c = testo[i]
        if testo.startswith("//", i):
            j = testo.find("\n", i)
            i = n if j < 0 else j
            continue
        if testo.startswith("/*", i):
            prof, j = 0, i
            while j < n:
                if testo.startswith("/*", j):
                    prof, j = prof + 1, j + 2
                elif testo.startswith("*/", j):
                    prof, j = prof - 1, j + 2
                    if prof == 0:
                        break
                else:
                    j += 1
            pezzo = re.sub(r"[^\n]", " ", testo[i:j])
            con.append(pezzo); senza.append(pezzo)
            i = j
            continue
        m = STRINGA_GREZZA.match(testo, i)
        if m and (i == 0 or not (testo[i - 1].isalnum() or testo[i - 1] == "_")):
            j = stringa(m.end(), '"' + m.group(1))
        elif c == '"':
            j = i + 1
            while j < n and testo[j] != '"':
                j += 2 if testo[j] == "\\" else 1
            j = min(j + 1, n)
        elif c == "'" and testo.startswith("\\", i + 1):
            j = stringa(i + 3, "'")
        elif c == "'" and i + 2 < n and testo[i + 2] == "'":
            j = i + 3
        else:
            con.append(c); senza.append(c)
            i += 1
            continue
        con.append(testo[i:j])
        senza.append(re.sub(r"[^\n]", " ", testo[i:j]))
        i = j
    return "".join(con).split("\n"), "".join(senza).split("\n")

guai, toglie = [], False
FILE = sorted(glob.glob("src/remotek/**/*.rs", recursive=True)) + ["src/remotek_cli.rs"]
for f in FILE:
    con, senza = leggi(open(f, encoding="utf-8").read())
    test, aperto, profondita = False, False, 0
    vive = []  # le righe fuori dai test, per IMPORTA_VAR
    for n, (codice, spoglia) in enumerate(zip(con, senza), 1):
        inizio = 0
        if not test and spoglia.strip().startswith("#[cfg(test)]"):
            test, aperto, profondita = True, False, 0
            inizio = spoglia.index("#[cfg(test)]") + len("#[cfg(test)]")
        if test:
            for k in range(inizio, len(spoglia)):
                ch = spoglia[k]
                if ch == "{":
                    profondita, aperto = profondita + 1, True
                elif ch == "}":
                    profondita -= 1
                if (ch == "}" and aperto and profondita <= 0) or (ch == ";" and not aperto and profondita <= 0):
                    test, inizio = False, k + 1
                    break
            else:
                vive.append("")
                continue
        codice = codice[inizio:]
        vive.append(codice)
        vietati = SENZA_OS_LOGIN if f in OS_LOGIN_DEL_PC else SENZA_CUSTOM_TXT if f in CUSTOM_TXT_DEL_PC else VIETATI
        if vietati.search(codice):
            guai.append("%s:%d: %s" % (f, n, codice.strip()))
        if "IS_TERMINAL_ADMIN" in codice:
            if 'remove_var("IS_TERMINAL_ADMIN")' in codice:
                toglie = True
            else:
                guai.append("%s:%d: IS_TERMINAL_ADMIN non solo tolta" % (f, n))
    tutto = "\n".join(vive)
    for m in IMPORTA_VAR.finditer(tutto):
        riga = tutto.count("\n", 0, m.start()) + 1
        guai.append("%s:%d: %s (importa %s)" % (f, riga, vive[riga - 1].strip(), " ".join(m.group(0).split())))
if not toglie:
    guai.append("src/remotek: IS_TERMINAL_ADMIN non e' tolta dall'ambiente")
print("\n".join(guai))
PY2
) || esito_cli="${esito_cli:-}"$'\n'"controllo di remotek-cli non eseguito: python3 terminato con errore"
if [ -z "$esito_cli" ]; then
  ok "remotek-cli: nessuna via per la password del PC, nessun os_login, IS_TERMINAL_ADMIN tolta"
else
  while IFS= read -r r; do
    [ -n "$r" ] && errore "$r"
  done <<<"$esito_cli"
fi

# --- 20. Il PC firma le richieste all'API -------------------------------------
# ADR-0023 (REM-2026-006): l'uuid del PC va a hbbs in chiaro, quindi sysinfo,
# heartbeat e audit (conn, file, alarm, tutti da post_audit_async) portano
# l'intestazione X-Remotek-Firma di src/remotek/firma.rs, e il sysinfo la
# chiave pubblica (`pk`). Un merge che riporta le intestazioni vuote di
# upstream ("" come terzo argomento di post_request) deve fermarsi qui; resta
# senza firma solo sysinfo_ver, che non e' una rotta del dispositivo. Se
# python3 fallisce il controllo non e' eseguito ed e' un errore.
esito_firma=$(python3 - <<'PY'
import re
def codice(f):
    return "\n".join(r.split("//", 1)[0] for r in open(f, encoding="utf-8"))
guai = []
s = codice("src/hbbs_http/sync.rs")
chiamate = re.findall(r"crate::post_request\((.*?)\)\.await", s, re.S)
firmate = [c for c in chiamate if "sysinfo_ver" not in c]
if len(firmate) != 2:
    guai.append("src/hbbs_http/sync.rs: attese 2 post_request da firmare (sysinfo, heartbeat), trovate %d" % len(firmate))
for c in firmate:
    if not re.search(r",\s*&firma\s*$", c):
        guai.append("src/hbbs_http/sync.rs: post_request(%s) senza la firma" % " ".join(c.split()))
if len(re.findall(r"crate::remotek::firma::intestazione\(", s)) != 2:
    guai.append("src/hbbs_http/sync.rs: sysinfo e heartbeat non calcolano entrambi la firma")
if 'v["pk"] = json!(crate::remotek::firma::chiave_pubblica())' not in s:
    guai.append("src/hbbs_http/sync.rs: il sysinfo non porta la chiave pubblica (pk)")
c = codice("src/server/connection.rs")
m = re.search(r"async fn post_audit_async\(url: String, v: Value\) -> ResultType<String> \{(.*?)\n    \}", c, re.S)
if not m:
    guai.append("src/server/connection.rs: post_audit_async non trovata")
elif "crate::remotek::firma::intestazione(&url, &corpo)" not in m.group(1) or not re.search(r"post_request\(url, corpo, &firma\)", m.group(1)):
    guai.append("src/server/connection.rs: post_audit_async manda l'audit senza firma")
if '"ms": crate::remotek::firma::ora_ms(),' not in c:
    guai.append("src/server/connection.rs: l'audit dei file senza il campo ms (due audit uguali avrebbero la stessa firma)")
if len(re.findall(r"crate::post_request\(", c)) != 1:
    guai.append("src/server/connection.rs: un post_request fuori da post_audit_async")
print("\n".join(guai))
PY
) || esito_firma="${esito_firma:-}"$'\n'"controllo della firma non eseguito: python3 terminato con errore"
if [ -z "$esito_firma" ]; then
  ok "sysinfo, heartbeat e audit del PC firmati, sysinfo con pk (ADR-0023)"
else
  while IFS= read -r r; do
    [ -n "$r" ] && errore "$r"
  done <<<"$esito_firma"
fi

# --- 21. Trascrizione delle sessioni terminale --------------------------------
# ADR-0021, regole 5 e 6: ogni sessione terminale si trascrive dal PC
# controllato (src/remotek/trascrizione.rs) e la shell non sopravvive alla
# connessione, qualunque cosa chieda il controllante. Un merge che toglie una
# delle chiamate da src/server/connection.rs, o che riporta terminal_persistent
# a seguire il controllante (login o opzione), o che toglie la vista del
# terminale dal connection manager (il cliente la vede e la chiude),
# deve fermarsi qui. Se python3
# fallisce il controllo non e' eseguito ed e' un errore.
esito_trascr=$(python3 - <<'PY'
import re
def codice(f):
    return "\n".join(r.split("//", 1)[0] for r in open(f, encoding="utf-8"))
guai = []
c = codice("src/server/connection.rs")
attese = {
    "ingresso": r"Some\(message::Union::TerminalAction\(action\)\) => \{\s*if self\.terminal \{\s*crate::remotek::trascrizione::ingresso\(\s*&mut self\.trascrizione,\s*self\.inner\.id,\s*&self\.tx_post_seq,\s*&self\.tx_to_cm,\s*&action,\s*crate::remotek::lasciapassare::exec\(self\.lasciapassare\.as_ref\(\)\),?\s*\);",
    "uscita": r"crate::remotek::trascrizione::uscita\(&mut conn\.trascrizione, &msg\);\s*let msg: &Message = &msg;",
    "tick": r"_ = second_timer\.tick\(\) => \{(?:(?!\.tick\(\) =>).)*?if let Some\(t\) = conn\.trascrizione\.as_mut\(\) \{\s*t\.tick\(\);",
}
for nome, rx in attese.items():
    if not re.search(rx, c, re.S):
        guai.append("src/server/connection.rs: manca la cattura della trascrizione (%s)" % nome)
for m in re.finditer(r"self\.terminal_persistent\s*=\s*([^;]*);", c):
    if m.group(1).strip() not in ("false", "persistent"):
        guai.append("src/server/connection.rs: terminal_persistent = %s (deve restare false)" % " ".join(m.group(1).split()))
if re.search(r"\.update_terminal_persistence\(", c):
    guai.append("src/server/connection.rs: update_terminal_persistence richiamata (la shell tornerebbe persistente)")
# La vista del CM: l'output arriva al modello nostro e il pannello a lato di
# un cliente terminale e' la vista in sola lettura.
if "RemotekTerminaleCm.istanza.onEvento(evt);" not in codice("flutter/lib/models/model.dart"):
    guai.append("flutter/lib/models/model.dart: l'output del terminale non arriva alla vista del CM")
if not re.search(r"clientType == ClientType\.terminal\) \{\s*return RemotekVistaTerminale\(", codice("flutter/lib/desktop/pages/server_page.dart")):
    guai.append("flutter/lib/desktop/pages/server_page.dart: il CM non mostra la vista del terminale")
if "crate::remotek::trascrizione::pulizia" not in codice("src/server.rs"):
    guai.append("src/server.rs: manca la pulizia delle trascrizioni locali all'avvio del servizio")
print("\n".join(guai))
PY
) || esito_trascr="${esito_trascr:-}"$'\n'"controllo della trascrizione non eseguito: python3 terminato con errore"
if [ -z "$esito_trascr" ]; then
  ok "sessioni terminale trascritte e non persistenti (ADR-0021, regole 5 e 6)"
else
  while IFS= read -r r; do
    [ -n "$r" ] && errore "$r"
  done <<<"$esito_trascr"
fi

# --- 22. Il dialogo del server bloccato non importa ----------------------------
# ADR-0025: con server, relay, API e chiave bloccati il dialogo "ID/Relay
# Server" (flutter/lib/mobile/widgets/dialog.dart) toglie l'import con
# .sublist(1), cioe' togliendo il primo dei due widget di
# ServerConfigImportExportWidgets (flutter/lib/common/widgets/
# setting_widgets.dart, file di upstream). Se upstream cambia l'ordine o mette
# un widget davanti, sparirebbe l'export e l'import resterebbe: il primo
# elemento della lista deve essere il Tooltip 'Import server config'. Se
# python3 fallisce il controllo non e' eseguito ed e' un errore.
esito_dialogo=$(python3 - <<'PY'
import re
def codice(f):
    return "\n".join(r for r in open(f, encoding="utf-8").read().splitlines() if not r.lstrip().startswith("//"))
guai = []
SW = "flutter/lib/common/widgets/setting_widgets.dart"
DLG = "flutter/lib/mobile/widgets/dialog.dart"
corpi = re.findall(r"^List<Widget> ServerConfigImportExportWidgets\((.*?)^\}$", codice(SW), re.M | re.S)
if len(corpi) != 1:
    guai.append("%s: le definizioni di ServerConfigImportExportWidgets sono %d, attesa 1" % (SW, len(corpi)))
elif not re.search(r"return \[\s*Tooltip\(\s*message:\s*translate\('Import server config'\)", corpi[0]):
    guai.append("%s: il primo widget di ServerConfigImportExportWidgets non e' piu' il Tooltip 'Import server config': il .sublist(1) del dialogo bloccato toglierebbe altro e lascerebbe l'import" % SW)
if ".sublist(bloccato ? 1 : 0)" not in codice(DLG):
    guai.append("%s: il dialogo del server non toglie piu' l'import quando le quattro chiavi sono bloccate" % DLG)
print("\n".join(guai))
PY
) || esito_dialogo="${esito_dialogo:-}"$'\n'"controllo del dialogo del server non eseguito: python3 terminato con errore"
if [ -z "$esito_dialogo" ]; then
  ok "il dialogo del server bloccato toglie l'import, primo widget di ServerConfigImportExportWidgets (ADR-0025)"
else
  while IFS= read -r r; do
    [ -n "$r" ] && errore "$r"
  done <<<"$esito_dialogo"
fi

# --- 23. Il terminale da utente non gira elevato -----------------------------
# ADR-0028, caso 1: handle_installed_user (src/server/connection.rs) prende il
# token di explorer.exe della console, che con l'Administrator predefinito o
# con UAC spento e' a integrita' alta. Prima di salvarlo in
# terminal_user_token passa da crate::remotek::token_terminale::abbassa, e se
# non si abbassa il terminale si rifiuta con RIFIUTO; il ramo Ok salva il
# token che abbassa ha dato (UserToken::new(t)). Il token dell'utente si
# costruisce solo li' (una sola CurrentLogonUser(UserToken::new(..)) nel file,
# dopo la chiamata): un merge che lo salva altrove, o di ripiego, si ferma qui.
# In src/remotek/token_terminale.rs `ristretto` chiama CreateRestrictedToken
# con FLAG_RISTRETTO, e FLAG_RISTRETTO e' LUA_TOKEN | DISABLE_MAX_PRIVILEGE:
# i test provano il valore della costante, non che la chiamata la usi.
# In `fill_terminal_user_token` (Windows) il client non installato arriva a
# `TerminalUserToken::SelfUser`, il token del processo, solo dopo
# `token_terminale::portatile(crate::platform::is_elevated(None))`: se il
# processo e' elevato, SelfUser solo con `scelta_terminale::come_amministratore`
# (lasciapassare da amministratore e scelta del cliente, Pc::PortatileElevato),
# altrimenti RIFIUTO_PORTATILE: e' codice Windows che la CI delle MR non
# compila e nessun test prova.
# Nel login (ADR-0028, regola 1) i due rifiuti del client non installato,
# `scelta_terminale::rifiuto` col modo amministratore del lasciapassare,
# mandano send_login_error e tornano prima di try_start_cm_ipc, del ramo senza
# clic e dei rami del clic e della password: il cliente non vede finestre. In
# src/remotek/scelta_terminale.rs `rifiuto` da' RIFIUTO_SOLO_AMMINISTRATORE al
# portatile elevato senza e RIFIUTO_NIENTE_AMMINISTRATORE al non elevato con.
# Se python3 fallisce il controllo non e' eseguito ed e' un errore.
esito_token=$(python3 - <<'PY'
import re
def codice(f):
    return "\n".join(r.split("//", 1)[0] for r in open(f, encoding="utf-8"))
guai = []
F = "src/server/connection.rs"
c = codice(F)
corpi = re.findall(r"^    fn handle_installed_user\(&mut self\) -> Option<&'static str> \{\n(.*?)^    \}$", c, re.M | re.S)
costruzioni = re.findall(r"CurrentLogonUser\(\s*crate::terminal_service::UserToken::new\(", c)
if len(corpi) != 1:
    guai.append("%s: le definizioni di handle_installed_user sono %d, attesa 1" % (F, len(corpi)))
else:
    corpo = corpi[0]
    chiamata = corpo.find("crate::remotek::token_terminale::abbassa(")
    salvato = corpo.find("CurrentLogonUser(")
    if chiamata < 0:
        guai.append("%s: handle_installed_user non abbassa piu' il token dell'utente (token_terminale::abbassa)" % F)
    elif salvato < chiamata:
        guai.append("%s: handle_installed_user salva il token dell'utente prima di abbassarlo" % F)
    else:
        ok = re.search(r"token_terminale::abbassa\([^)]*\)\s*\{\s*Ok\((\w+)\)\s*=>(.*?)\bErr\(", corpo, re.S)
        if not ok or not re.search(r"CurrentLogonUser\(\s*crate::terminal_service::UserToken::new\(%s\)" % ok.group(1), ok.group(2)):
            guai.append("%s: handle_installed_user, nel ramo Ok di token_terminale::abbassa, non salva il token abbassato (UserToken::new(t))" % F)
    if "Some(crate::remotek::token_terminale::RIFIUTO)" not in corpo:
        guai.append("%s: handle_installed_user non rifiuta il terminale se il token non si abbassa" % F)
if len(costruzioni) != 1:
    guai.append("%s: il token dell'utente del terminale si costruisce in %d punti, atteso 1 (dopo token_terminale::abbassa)" % (F, len(costruzioni)))
riempi = re.findall(r"^    fn fill_terminal_user_token\(&mut self, username: &str, password: &str\) -> Option<&'static str> \{\n(.*?)^    \}$", c, re.M | re.S)
if len(riempi) != 1 or not re.search(r"crate::remotek::token_terminale::portatile\(crate::platform::is_elevated\(None\)\)\s*\{\s*if crate::remotek::scelta_terminale::come_amministratore\(\s*crate::remotek::lasciapassare::amministratore\(self\.lasciapassare\.as_ref\(\)\),\s*crate::remotek::scelta_terminale::Pc::PortatileElevato,\s*self\.amministratore_scelto,?\s*\)\s*\{\s*self\.terminal_user_token = Some\(TerminalUserToken::SelfUser\);\s*return None;\s*\}\s*log::error!\([^;]*\);\s*return Some\(crate::remotek::token_terminale::RIFIUTO_PORTATILE\);\s*\}\s*self\.terminal_user_token = Some\(TerminalUserToken::SelfUser\);\s*None\s*$", riempi[0], re.S):
    guai.append("%s: fill_terminal_user_token (Windows) da' SelfUser al client non installato elevato senza scelta_terminale::come_amministratore (lasciapassare e scelta), o non rifiuta piu' con RIFIUTO_PORTATILE" % F)
RIF = r"if let Some\(rifiuto\) = crate::remotek::scelta_terminale::rifiuto\(\s*crate::remotek::lasciapassare::amministratore\(self\.lasciapassare\.as_ref\(\)\),\s*self\.terminal,\s*&lr\.os_login\.username,\s*crate::remotek::scelta_terminale::pc\(\),?\s*\)\s*\{\s*self\.send_login_error\(rifiuto\)\.await;\s*sleep\(1\.\)\.await;\s*return false;\s*\}"
rifiuti = list(re.finditer(RIF, c))
chiamate_rifiuto = re.findall(r"scelta_terminale::rifiuto\(", c)
if len(rifiuti) != 1 or len(chiamate_rifiuto) != 1:
    guai.append("%s: i rifiuti del client non installato prima della finestra (scelta_terminale::rifiuto, send_login_error, return false) sono %d, atteso 1" % (F, len(rifiuti)))
else:
    dopo = c[rifiuti[0].end():]
    for segno, cosa in (("self.try_start_cm_ipc();", "try_start_cm_ipc"), ("if crate::remotek::non_presidiato::senza_clic(", "il ramo senza clic"), ("if (password::approve_mode() == ApproveMode::Click", "i rami del clic e della password")):
        if segno not in dopo or (segno in c[:rifiuti[0].start()] and c.rfind(segno, 0, rifiuti[0].start()) > c.rfind("async fn handle_login_request_without_validation", 0, rifiuti[0].start())):
            guai.append("%s: il rifiuto del client non installato non viene prima di %s" % (F, cosa))
S = "src/remotek/scelta_terminale.rs"
s = codice(S)
if not re.search(r"match \(pc, lasciapassare_amministratore\) \{\s*\(Pc::PortatileElevato, false\) => Some\(token_terminale::RIFIUTO_SOLO_AMMINISTRATORE\),\s*\(Pc::PortatileNonElevato, true\) => Some\(token_terminale::RIFIUTO_NIENTE_AMMINISTRATORE\),\s*_ => None,\s*\}", s):
    guai.append("%s: rifiuto non da' piu' RIFIUTO_SOLO_AMMINISTRATORE al portatile elevato senza lasciapassare da amministratore e RIFIUTO_NIENTE_AMMINISTRATORE al non elevato con" % S)
T = "src/remotek/token_terminale.rs"
t = codice(T)
if not re.search(r"^pub const FLAG_RISTRETTO: u32 = LUA_TOKEN \| DISABLE_MAX_PRIVILEGE;$", t, re.M):
    guai.append("%s: FLAG_RISTRETTO non e' piu' LUA_TOKEN | DISABLE_MAX_PRIVILEGE" % T)
ristretti = re.findall(r"^    fn ristretto\(token: HANDLE\) -> ResultType<HANDLE> \{\n(.*?)^    \}$", t, re.M | re.S)
chiamate = re.findall(r"CreateRestrictedToken\(", t)
if len(ristretti) != 1 or len(chiamate) != 1 or not re.search(r"CreateRestrictedToken\(\s*token,\s*CREATE_RESTRICTED_TOKEN_FLAGS\(FLAG_RISTRETTO\),", ristretti[0]):
    guai.append("%s: ristretto non chiama piu' CreateRestrictedToken(token, CREATE_RESTRICTED_TOKEN_FLAGS(FLAG_RISTRETTO), ...), o la chiamata e' altrove" % T)
print("\n".join(guai))
PY
) || esito_token="${esito_token:-}"$'\n'"controllo del token del terminale non eseguito: python3 terminato con errore"
if [ -z "$esito_token" ]; then
  ok "il terminale da utente usa il token abbassato con FLAG_RISTRETTO, o si rifiuta; il portatile elevato solo col consenso, i due rifiuti prima della finestra (ADR-0028)"
else
  while IFS= read -r r; do
    [ -n "$r" ] && errore "$r"
  done <<<"$esito_token"
fi

# --- 24. Il lasciapassare dell'agente -----------------------------------------
# ADR-0028: il PC accetta il lasciapassare solo se la firma e' della chiave
# pubblica dell'API Remotek (setup-lab, 111), cablata in
# src/remotek/lasciapassare.rs come CHIAVE: un'altra chiave, o una costante
# vuota (funzione spenta), si ferma qui. In src/server/connection.rs il
# lasciapassare esce dal login (`lasciapassare::togli(&mut lr)`) prima di
# `handle_login_request_without_validation`, cosi' non resta in `self.lr` ne'
# arriva a `try_start_desktop`, e l'audit ne porta il nonce
# (`lasciapassare::audit`). Il campo `lasciapassare` si azzera a ogni
# LoginRequest, subito dopo `reset_session_scope_for_login()`: senza, un login
# di terminale valido seguito da uno desktop sulla stessa connessione
# porterebbe il nonce nell'audit. Nello scambio dei lati (`SwitchSidesResponse`)
# prima del controllo dell'uuid non si tocca niente (ne' il login ne'
# l'ambito: un reset prima dell'uuid farebbe di una richiesta di terminale,
# con un uuid qualunque, un desktop da autorizzare col clic); dopo, come in
# upstream 1.5.0 (rustdesk/rustdesk@96e2a33, sez. 27), un login che non e' di
# desktop si rifiuta, poi il reset, il login e subito l'azzeramento del
# lasciapassare. Se python3 fallisce il controllo non e' eseguito ed e' un
# errore.
CHIAVE_LASCIAPASSARE='Dv+D4Cwob7srUHd6Is+MZToqnKbrMt5vVFPqHEaB7sg='
esito_lasciapassare=$(python3 - "$CHIAVE_LASCIAPASSARE" <<'PY'
import re, sys
attesa = sys.argv[1]
guai = []
F = "src/remotek/lasciapassare.rs"
chiavi = re.findall(r'^pub const CHIAVE: &str = "([^"]*)";$', open(F, encoding="utf-8").read(), re.M)
if chiavi != [attesa]:
    guai.append("%s: la chiave del lasciapassare non e' quella dell'API Remotek: %s" % (F, ", ".join(repr(k) for k in chiavi) or "nessuna costante CHIAVE"))
C = "src/server/connection.rs"
c = "\n".join(r.split("//", 1)[0] for r in open(C, encoding="utf-8"))
togli = c.find("crate::remotek::lasciapassare::togli(&mut lr)")
login = c.find("self.handle_login_request_without_validation(&lr)")
if togli < 0 or login < 0 or togli > login:
    guai.append("%s: il lasciapassare non esce dal login prima di handle_login_request_without_validation" % C)
if len(re.findall(r"self\.reset_session_scope_for_login\(\);", c)) != 2 or not re.search(r"\{\s*return true;\s*\}\s*self\.reset_session_scope_for_login\(\);\s*self\.lasciapassare = None;", c):
    guai.append("%s: il lasciapassare non si azzera a ogni login (self.lasciapassare = None dopo reset_session_scope_for_login)" % C)
scambio = re.search(r"Some\(message::Union::SwitchSidesResponse\(_s\)\) = msg\.union \{(.*?)if uuid == uuid_old \{(.*?)self\.from_switch = true;", c, re.S)
if not scambio or not re.fullmatch(r"\s*if lr\.union\.is_some\(\) \{.*?return false;\s*\}\s*self\.reset_session_scope_for_login\(\);\s*self\.handle_login_request_without_validation\(&lr\)\.await;\s*self\.lasciapassare = None;\s*self\.amministratore_scelto = false;\s*#\[cfg\(not\(target_os = \"ios\"\)\)\]\s*self\.azzera_token_terminale\(\);\s*", scambio.group(2), re.S):
    guai.append("%s: lo scambio dei lati (SwitchSidesResponse), con l'uuid giusto, non rifiuta piu' un login non desktop o non azzera lasciapassare, scelta e token del terminale subito dopo il login" % C)
elif "reset_session_scope_for_login" in scambio.group(1) or "handle_login_request_without_validation" in scambio.group(1):
    guai.append("%s: lo scambio dei lati applica il login o cambia l'ambito della sessione prima del controllo dell'uuid" % C)
if "crate::remotek::lasciapassare::audit(" not in c:
    guai.append("%s: l'audit della connessione non porta il lasciapassare" % C)
print("\n".join(guai))
PY
) || esito_lasciapassare="${esito_lasciapassare:-}"$'\n'"controllo del lasciapassare non eseguito: python3 terminato con errore"
if [ -z "$esito_lasciapassare" ]; then
  ok "lasciapassare: chiave dell'API Remotek, tolto dal login prima di ogni uso, azzerato a ogni login e nello scambio dei lati subito dopo il login, che arriva solo dopo l'uuid, nonce nell'audit (ADR-0028)"
else
  while IFS= read -r r; do
    [ -n "$r" ] && errore "$r"
  done <<<"$esito_lasciapassare"
fi

# --- 25. Il login del terminale non usa le credenziali di Windows -----------
# ADR-0021 e ADR-0028: in handle_hash (src/client.rs), per ConnType::TERMINAL,
# os_login.username e' sempre vuoto e os_login.password e' solo il
# lasciapassare di remotek-cli (`remotek_lasciapassare`, vuoto per il client
# Flutter). Uno username non vuoto e' il modo amministratore di upstream con
# le credenziali di Windows: sul PC la shell girerebbe come SYSTEM senza
# lasciapassare. Se python3 fallisce il controllo non e' eseguito ed e' un
# errore.
esito_os_login=$(python3 - <<'PY'
import re
guai = []
F = "src/client.rs"
c = "\n".join(r.split("//", 1)[0] for r in open(F, encoding="utf-8"))
corpi = re.findall(r"^pub async fn handle_hash\((.*?)^\}$", c, re.M | re.S)
if len(corpi) != 1:
    guai.append("%s: le definizioni di handle_hash sono %d, attesa 1" % (F, len(corpi)))
else:
    corpo = corpi[0]
    if not re.search(r"let is_terminal = lc\.read\(\)\.unwrap\(\)\.conn_type\.eq\(&ConnType::TERMINAL\);", corpo):
        guai.append("%s: handle_hash non distingue piu' il terminale (is_terminal)" % F)
    # ADR-0036 e ADR-0039: lo stesso per il tunnel e lo schermo di remotek-cli
    # (tunnel::login_del_tunnel, schermo::login_dello_schermo).
    if not re.search(r"let lasciapassare_nel_login = is_terminal\s*\|\| crate::remotek::tunnel::login_del_tunnel\(&lc\.read\(\)\.unwrap\(\)\)\s*\|\| crate::remotek::schermo::login_dello_schermo\(&lc\.read\(\)\.unwrap\(\)\);\s*let \(os_username, os_password\) = if lasciapassare_nel_login \{\s*\(\s*\"\"\.to_owned\(\),\s*lc\.read\(\)\.unwrap\(\)\.remotek_lasciapassare\.clone\(\)\s*\)\s*\} else", corpo):
        guai.append("%s: handle_hash, per il terminale, non manda piu' os_login.username vuoto e il solo lasciapassare" % F)
print("\n".join(guai))
PY
) || esito_os_login="${esito_os_login:-}"$'\n'"controllo del login del terminale non eseguito: python3 terminato con errore"
if [ -z "$esito_os_login" ]; then
  ok "il login del terminale manda os_login.username vuoto e solo il lasciapassare (ADR-0028)"
else
  while IFS= read -r r; do
    [ -n "$r" ] && errore "$r"
  done <<<"$esito_os_login"
fi

# --- 26. SYSTEM solo col lasciapassare e la scelta del cliente -------------
# ADR-0028, caso 2: su un PC installato il terminale senza os_login gira come
# SYSTEM (TerminalUserToken::SelfUser nel ramo di is_installed di
# fill_terminal_user_token) solo se scelta_terminale::come_amministratore e'
# vero: lasciapassare valido e `amministratore_scelto` (il portatile elevato
# alla sez. 23). Quel campo diventa vero
# solo nel ramo `ipc::Data::RemotekSceltaAmministratore`, col valore di
# scelta_terminale::scelta (lasciapassare valido, terminale, PC che da'
# l'amministratore: installato o portatile elevato), e torna falso a ogni
# login e scambio dei lati. Le due funzioni restano l'AND delle loro condizioni. Un merge che da' SYSTEM per un'altra
# strada, o senza lasciapassare, si ferma qui. Se python3 fallisce il
# controllo non e' eseguito ed e' un errore.
esito_sistema=$(python3 - <<'PY'
import re
guai = []
def codice(f):
    return "\n".join(r.split("//", 1)[0] for r in open(f, encoding="utf-8"))
C = "src/server/connection.rs"
c = codice(C)
riempi = re.findall(r"^    fn fill_terminal_user_token\(&mut self, username: &str, password: &str\) -> Option<&'static str> \{\n(.*?)^    \}$", c, re.M | re.S)
installato = re.search(r"if crate::platform::is_installed\(\) \{(.*?)return self\.handle_installed_user\(\);", riempi[0], re.S) if len(riempi) == 1 else None
if not installato or not re.fullmatch(r"\s*if crate::remotek::scelta_terminale::come_amministratore\(\s*crate::remotek::lasciapassare::amministratore\(self\.lasciapassare\.as_ref\(\)\),\s*crate::remotek::scelta_terminale::Pc::Installato,\s*self\.amministratore_scelto,?\s*\)\s*\{\s*self\.terminal_user_token = Some\(TerminalUserToken::SelfUser\);\s*return None;\s*\}\s*", installato.group(1)):
    guai.append("%s: nel ramo installato di fill_terminal_user_token SelfUser (SYSTEM) non e' legato solo a scelta_terminale::come_amministratore(lasciapassare, scelta)" % C)
assegnazioni = [" ".join(a.split()) for a in re.findall(r"amministratore_scelto = ([^;]+);", c)]
# Nell'inizializzazione della struttura, non la dichiarazione del campo.
assegnazioni += [a for a in re.findall(r"^\s*amministratore_scelto: (\w+),$", c, re.M) if a != "bool"]
falsi = [a for a in assegnazioni if a == "false"]
scelte = re.findall(r"ipc::Data::RemotekSceltaAmministratore => \{\s*conn\.amministratore_scelto = crate::remotek::scelta_terminale::scelta\(\s*crate::remotek::lasciapassare::amministratore\(conn\.lasciapassare\.as_ref\(\)\),\s*conn\.terminal,\s*crate::remotek::scelta_terminale::pc\(\),\s*conn\.authorized,", c)
# Caso 3: l'unico altro vero, solo dentro il ramo non presidiato del login.
non_presidiati = re.findall(r"if crate::remotek::non_presidiato::senza_clic\(\s*crate::remotek::non_presidiato::abilitato\(\),\s*crate::remotek::non_presidiato::senza_clic_per\(\s*self\.lasciapassare\.as_ref\(\),?\s*\),\s*crate::remotek::non_presidiato::connessione\(&self\.lr\),\s*crate::remotek::scelta_terminale::windows_installato\(\),?\s*\) \{\s*self\.amministratore_scelto = true;", c)
if len(scelte) != 1 or len(non_presidiati) != 1 or len(assegnazioni) != len(falsi) + 2:
    guai.append("%s: amministratore_scelto diventa vero fuori da RemotekSceltaAmministratore (scelta_terminale::scelta con conn.authorized) e dal ramo non presidiato (assegnazioni: %s)" % (C, " | ".join(assegnazioni)))
if not re.search(r"self\.lasciapassare = None;\s*self\.amministratore_scelto = false;\s*#\[cfg\(not\(target_os = \"ios\"\)\)\]\s*self\.azzera_token_terminale\(\);\s*match lr\.union", c) or not re.search(r"self\.lasciapassare = None;\s*self\.amministratore_scelto = false;\s*#\[cfg\(not\(target_os = \"ios\"\)\)\]\s*self\.azzera_token_terminale\(\);\s*self\.from_switch = true;", c):
    guai.append("%s: la scelta dell'amministratore non si azzera a ogni login e scambio dei lati" % C)
S = "src/remotek/scelta_terminale.rs"
t = codice(S)
if not re.search(r"pub fn come_amministratore\([^)]*\) -> bool \{\s*lasciapassare_valido && pc\.amministratore\(\) && scelta_amministratore\s*\}", t):
    guai.append("%s: come_amministratore non e' piu' lasciapassare valido && PC che da' l'amministratore && scelta" % S)
if not re.search(r"let ammessa = lasciapassare_valido && terminale && pc\.amministratore\(\);", t):
    guai.append("%s: scelta non e' piu' lasciapassare valido && terminale && PC che da' l'amministratore" % S)
if not re.search(r"pub fn amministratore\(self\) -> bool \{\s*matches!\(self, Pc::Installato \| Pc::PortatileElevato\)\s*\}", t):
    guai.append("%s: l'amministratore si da' su un PC diverso da installato o portatile elevato" % S)
print("\n".join(guai))
PY
) || esito_sistema="${esito_sistema:-}"$'\n'"controllo di SYSTEM non eseguito: python3 terminato con errore"
if [ -z "$esito_sistema" ]; then
  ok "SYSTEM solo col lasciapassare valido e la scelta esplicita del cliente (ADR-0028, caso 2)"
else
  while IFS= read -r r; do
    [ -n "$r" ] && errore "$r"
  done <<<"$esito_sistema"
fi

# --- 27. Un login ripetuto non cambia l'ambito della sessione ---------------
# REM-2026-008, cherry-pick di rustdesk/rustdesk@594e638 (RustDesk 1.5.0):
# prima del clic la connessione accetta altri LoginRequest, ma il connection
# manager resta sulla finestra del primo. Il primo login fissa `login_scope`
# (digest di ID del controllante, tipo e bersaglio della sessione) e
# `check_login_scope` rifiuta un login ripetuto con un ambito diverso, prima di
# `handle_login_request_without_validation`; `login_scope` si scrive solo li'.
# Lo scambio dei lati vale solo per il desktop (rustdesk/rustdesk@96e2a33,
# RustDesk 1.5.0: con l'uuid giusto un login non desktop si rifiuta; nel
# registro una SwitchSidesRequest ha il suo nome e fuori dal desktop e' fuori
# ambito). Il lasciapassare dell'agente vale solo nel primo login
# (`lasciapassare::solo_al_primo_login`, col valore di `login_scope` letto
# prima del controllo) e a ogni login non autorizzato si azzera anche il
# token del terminale (`azzera_token_terminale`, che chiude l'handle come il
# Drop): token, lasciapassare e audit vengono dallo stesso login. La sezione
# resta finche' non arriva il merge della 1.5.0, poi si confronta col codice
# di upstream. Se python3 fallisce il controllo non e' eseguito ed e' un
# errore.
esito_ambito=$(python3 - <<'PY'
import re
guai = []
def codice(f):
    return "\n".join(r.split("//", 1)[0] for r in open(f, encoding="utf-8"))
C = "src/server/connection.rs"
c = codice(C)
if not re.search(r"^\s*login_scope: Option<\[u8; 32\]>,$", c, re.M) or not re.search(r"^\s*login_scope: None,$", c, re.M):
    guai.append("%s: manca il campo login_scope, o non parte vuoto" % C)
digest = re.search(r"fn login_scope_digest\(lr: &LoginRequest\) -> \[u8; 32\] \{(.*?)\n    \}\n", c, re.S)
if not digest:
    guai.append("%s: manca login_scope_digest" % C)
else:
    d = digest.group(1)
    attesi = ["push(lr.my_id.as_bytes());", "Some(login_request::Union::FileTransfer(ft))", "Some(login_request::Union::ViewCamera(vc))", "Some(login_request::Union::Terminal(t))", "Some(login_request::Union::PortForward(pf))", "push(service_id.as_bytes());", "push(host.as_bytes());", "push(dir.as_bytes());"]
    mancano = [a for a in attesi if a not in d]
    if mancano or not re.search(r"None \| Some\(_\) => push\(b\"remote\"\)", d):
        guai.append("%s: login_scope_digest non copre piu' ID del controllante, tipo e bersaglio della sessione (%s)" % (C, ", ".join(mancano) or "ripiego remote"))
controllo = re.search(r"async fn check_login_scope\(&mut self, lr: &LoginRequest\) -> bool \{(.*?)\n    \}\n", c, re.S)
if not controllo or not re.search(r"Some\(initial\) if initial != requested => \{.*?self\.send_login_error\([^)]*\)\.await;\s*false\s*\}", controllo.group(1), re.S) or not re.search(r"None => \{\s*self\.login_scope = Some\(requested\);\s*true\s*\}", controllo.group(1)):
    guai.append("%s: check_login_scope non rifiuta piu' un ambito diverso dal primo, o non lo fissa al primo login" % C)
ramo = re.search(r"if let Some\(message::Union::LoginRequest\(mut lr\)\) = msg\.union \{(.*?)self\.handle_login_request_without_validation\(&lr\)\.await;", c, re.S)
if not ramo or not re.fullmatch(r"\s*let lasciapassare = crate::remotek::lasciapassare::togli\(&mut lr\);\s*let primo_login = self\.login_scope\.is_none\(\);\s*let con_lasciapassare = lasciapassare\.is_some\(\);\s*if primo_login \{\s*self\.lasciapassare_al_primo_login = con_lasciapassare;\s*\}\s*if !self\.check_login_scope\(&lr\)\.await \{\s*return false;\s*\}\s*let lasciapassare = crate::remotek::lasciapassare::solo_al_primo_login\(\s*lasciapassare,\s*primo_login,\s*&lr\.my_id,?\s*\);\s*", ramo.group(1)):
    guai.append("%s: nel ramo LoginRequest, prima di handle_login_request_without_validation, non ci sono piu' solo togli, check_login_scope e solo_al_primo_login" % C)
assegna = re.findall(r"self\.login_scope =", c)
if len(assegna) != 1 or not controllo or "self.login_scope =" not in controllo.group(1):
    guai.append("%s: login_scope si scrive fuori da check_login_scope (%d assegnazioni)" % (C, len(assegna)))
azzera = re.search(r"fn azzera_token_terminale\(&mut self\) \{(.*?)\n    \}\n", c, re.S)
if not azzera or not re.fullmatch(r"\s*#\[cfg\(target_os = \"windows\"\)\]\s*if let Some\(TerminalUserToken::CurrentLogonUser\(token\)\) = self\.terminal_user_token\.take\(\) \{.*?CloseHandle\(HANDLE\(token\.as_raw\(\) as _\)\).*?\}\s*self\.terminal_user_token = None;\s*", azzera.group(1), re.S):
    guai.append("%s: azzera_token_terminale non toglie piu' il token (take, CloseHandle, None)" % C)
if not re.search(r"\{\s*return true;\s*\}\s*self\.reset_session_scope_for_login\(\);\s*self\.lasciapassare = None;\s*self\.amministratore_scelto = false;\s*#\[cfg\(not\(target_os = \"ios\"\)\)\]\s*self\.azzera_token_terminale\(\);\s*match lr\.union", c):
    guai.append("%s: un login non autorizzato non azzera piu' il token del terminale (azzera_token_terminale prima di match lr.union)" % C)
if 'Some(misc::Union::SwitchSidesRequest(_)) => "misc.switch_sides_request",' not in c:
    guai.append("%s: SwitchSidesRequest non ha piu' il suo nome nell'ambito della sessione (rustdesk/rustdesk@96e2a33)" % C)
if "fn login_scope_latches_session_scope_across_login_retries()" not in c:
    guai.append("%s: manca il test di upstream login_scope_latches_session_scope_across_login_retries" % C)
L = "src/remotek/lasciapassare.rs"
if not re.search(r"pub fn solo_al_primo_login\([^)]*\) -> Option<String> \{\s*if lasciapassare\.is_some\(\) && !primo_login \{.*?return None;\s*\}\s*lasciapassare\s*\}", codice(L), re.S):
    guai.append("%s: solo_al_primo_login non scarta piu' il lasciapassare di un login ripetuto" % L)
W = ".github/workflows/remotek-cli.yml"
w = open(W, encoding="utf-8").read()
for t in ("server::connection::test::login_scope", "server::connection::test::session_scope"):
    if t not in w:
        guai.append("%s: la CI Linux non fa piu' girare %s" % (W, t))
print("\n".join(guai))
PY
) || esito_ambito="${esito_ambito:-}"$'\n'"controllo dell'ambito del login non eseguito: python3 terminato con errore"
if [ -z "$esito_ambito" ]; then
  ok "un login ripetuto non cambia l'ambito della sessione ne' porta lasciapassare o token di prima; scambio dei lati solo desktop (REM-2026-008, rustdesk/rustdesk@594e638 e @96e2a33)"
else
  while IFS= read -r r; do
    [ -n "$r" ] && errore "$r"
  done <<<"$esito_ambito"
fi

# --- 28. L'agente sui server non presidiati abilitati ------------------------
# ADR-0028, caso 3: il terminale si autorizza senza clic (e gira come SYSTEM)
# solo con la chiave `remotek-agente` = `non-presidiato` del custom.txt
# firmato, letta solo da HARD_SETTINGS (non_presidiato::abilitato), un
# lasciapassare valido, un terminale e Windows col client installato
# (non_presidiato::senza_clic, l'AND delle quattro). Il ramo in
# connection.rs mette l'amministratore scelto, autorizza, registra la riga
# INFO a token pronto, dice al CM che la connessione e' gia' autorizzata e sta
# prima della scelta del modo di accettazione. I due rifiuti da is_prelogin non
# valgono per il caso 3, e solo per quello: nel login via rifiuta_prelogin con
# la stessa senza_clic, in fill_terminal_user_token col SelfUser del caso 3
# prima del rifiuto. In prelogin l'output del terminale non va al CM (in
# `ingresso` la vista si attacca solo se `vista_al_cm(is_prelogin())`), cosi'
# non si accumula verso un CM che non legge. La chiave non compare altrove nel
# codice: nessuna opzione locale la accende. I nonce del
# lasciapassare stanno su file (verifica_con_registro), protetto, e un errore
# del file vale come nonce gia' visto. Se python3 fallisce il controllo non e'
# eseguito ed e' un errore.
esito_non_presidiato=$(python3 - <<'PY'
import os, re
guai = []
def codice(f):
    return "\n".join(r.split("//", 1)[0] for r in open(f, encoding="utf-8"))
N = "src/remotek/non_presidiato.rs"
n = codice(N)
if 'pub const CHIAVE: &str = "remotek-agente";' not in n or 'pub const VALORE: &str = "non-presidiato";' not in n:
    guai.append("%s: la chiave non e' piu' remotek-agente = non-presidiato" % N)
abil = re.search(r"pub fn abilitato\(\) -> bool \{(.*?)\n\}\n", n, re.S)
if not abil or not re.fullmatch(r"\s*match HARD_SETTINGS\.read\(\) \{\s*Ok\(fisse\) => abilitato_da\(&fisse\),\s*Err\(_\) => false,\s*\}\s*", abil.group(1)):
    guai.append("%s: abilitato non legge piu' solo HARD_SETTINGS (spento se il lock non si prende)" % N)
if not re.search(r"pub fn abilitato_da\(fisse: &HashMap<String, String>\) -> bool \{\s*fisse\.get\(CHIAVE\)\.map_or\(false, \|v\| v == VALORE\)\s*\}", n):
    guai.append("%s: abilitato_da non confronta piu' la chiave col solo valore non-presidiato" % N)
if not re.search(r"pub fn senza_clic\([^)]*\) -> bool \{\s*let nella_sua_connessione = match ammesso_dall_elenco \{\s*Ammesso::No => false,\s*Ammesso::Terminale => connessione == Connessione::Terminale,\s*Ammesso::Tunnel => connessione == Connessione::PortForward,\s*Ammesso::Schermo => connessione == Connessione::Controllo,\s*\};\s*abilitato && nella_sua_connessione && windows_installato\s*\}", n):
    guai.append("%s: senza_clic non e' piu' l'AND di abilitato, ammesso dall'elenco nella sua connessione (terminale ed exec sul terminale, il tunnel sul port forward, lo schermo sul controllo) e Windows installato" % N)
if not re.search(r"pub fn rifiuta_prelogin\(prelogin: bool, senza_clic: bool\) -> bool \{\s*prelogin && !senza_clic\s*\}", n):
    guai.append("%s: rifiuta_prelogin non e' piu' prelogin && !senza_clic (il rifiuto da prelogin deve saltare solo il caso 3)" % N)
if not re.search(r"pub fn vista_al_cm\(prelogin: bool\) -> bool \{\s*!prelogin\s*\}", n):
    guai.append("%s: vista_al_cm non e' piu' !prelogin (in prelogin l'output del terminale non deve andare al CM)" % N)
for radice, _, file in os.walk("src"):
    for f in file:
        p = os.path.join(radice, f)
        if p != N and f.endswith((".rs", ".dart")) and re.search(r"remotek-agente(?!-destinazioni)", open(p, encoding="utf-8", errors="replace").read()):
            guai.append("%s: la chiave remotek-agente compare fuori da %s" % (p, N))
for radice, _, file in os.walk("flutter/lib"):
    for f in file:
        p = os.path.join(radice, f)
        if f.endswith(".dart") and re.search(r"remotek-agente(?!-destinazioni)", open(p, encoding="utf-8", errors="replace").read()):
            guai.append("%s: la chiave remotek-agente compare nell'interfaccia" % p)
C = "src/server/connection.rs"
c = codice(C)
rami = re.findall(r"if crate::remotek::non_presidiato::senza_clic\(\s*crate::remotek::non_presidiato::abilitato\(\),\s*crate::remotek::non_presidiato::senza_clic_per\(\s*self\.lasciapassare\.as_ref\(\),?\s*\),\s*crate::remotek::non_presidiato::connessione\(&self\.lr\),\s*crate::remotek::scelta_terminale::windows_installato\(\),?\s*\) \{\s*self\.amministratore_scelto = true;\s*if !self\.send_logon_response_and_keep_alive\(\)\.await \{\s*return false;\s*\}\s*if self\.authorized \{\s*if let Some\(v\) = self\.lasciapassare\.as_ref\(\) \{\s*crate::remotek::non_presidiato::registra\(&v\.agente, &v\.tecnico, &lr\.my_id\);\s*\}\s*\}\s*self\.try_start_cm\(lr\.my_id, lr\.my_name, self\.authorized\);\s*return true;\s*\}\s*if \(password::approve_mode\(\) == ApproveMode::Click", c)
# senza_clic compare tre volte: il ramo del login, l'eccezione al rifiuto da
# prelogin nel login, e il SelfUser del caso 3 in fill_terminal_user_token.
if len(rami) != 1 or c.count("non_presidiato::senza_clic(") != 3:
    guai.append("%s: il ramo non presidiato non e' piu' uno solo, con senza_clic, l'amministratore scelto, la riga INFO a token pronto e autorizzazione fatta, il CM gia' autorizzato, prima della scelta del modo di accettazione" % C)
# ADR-0028, caso 3: i due rifiuti da is_prelogin non valgono per il caso 3, e
# solo per quello. Nel login il rifiuto passa da rifiuta_prelogin con la stessa
# senza_clic; se manca o dipende da altro, qui si ferma.
if not re.search(r"if self\.terminal\s*&& lr\.os_login\.username\.trim\(\)\.is_empty\(\)\s*&& crate::remotek::non_presidiato::rifiuta_prelogin\(\s*crate::platform::is_prelogin\(\),\s*crate::remotek::non_presidiato::senza_clic\(\s*crate::remotek::non_presidiato::abilitato\(\),\s*crate::remotek::non_presidiato::senza_clic_per\(\s*self\.lasciapassare\.as_ref\(\),?\s*\),\s*crate::remotek::non_presidiato::connessione\(&self\.lr\),\s*crate::remotek::scelta_terminale::windows_installato\(\),?\s*\),?\s*\)\s*\{", c):
    guai.append("%s: il rifiuto da prelogin nel login non passa da rifiuta_prelogin con senza_clic (deve saltare solo il caso 3)" % C)
riempi = re.search(r"^    fn fill_terminal_user_token\(&mut self, username: &str, password: &str\) -> Option<&'static str> \{\n(.*?)^    \}$", c, re.M | re.S)
corpo = riempi.group(1) if riempi else ""
# Nel fill il SelfUser del caso 3 precede il rifiuto da prelogin, cosi' l'agente
# parte anche senza nessuno alla console; il caso 2 resta sotto, invariato.
caso3 = re.search(r"if crate::remotek::non_presidiato::senza_clic\(\s*crate::remotek::non_presidiato::abilitato\(\),\s*crate::remotek::non_presidiato::senza_clic_per\(\s*self\.lasciapassare\.as_ref\(\),?\s*\),\s*crate::remotek::non_presidiato::connessione\(&self\.lr\),\s*crate::remotek::scelta_terminale::windows_installato\(\),?\s*\) \{\s*self\.terminal_user_token = Some\(TerminalUserToken::SelfUser\);\s*return None;\s*\}", corpo)
prelogin = corpo.find("if crate::platform::is_prelogin()")
if not caso3 or prelogin == -1 or caso3.start() >= prelogin:
    guai.append("%s: in fill_terminal_user_token il SelfUser del caso 3 (senza_clic) non precede il rifiuto da prelogin" % C)
# In prelogin l'output del terminale non si accumula verso un CM che non legge:
# in `ingresso` la vista del CM si attacca solo se `vista_al_cm(is_prelogin())`.
T = "src/remotek/trascrizione.rs"
tr = codice(T)
ing = re.search(r"pub fn ingresso\(.*?\n\}\n", tr, re.S)
# Il ramo che sceglie la vista, non solo il testo: con `|| true` o coi rami
# scambiati il CM riceverebbe l'output anche in prelogin.
if not ing or not re.search(r"let vista = if crate::remotek::non_presidiato::vista_al_cm\(crate::platform::is_prelogin\(\)\)\s*\{\s*Some\(super::vista_cm::Vista::nuova\(conn_id, tx_cm\.clone\(\)\)\)\s*\}\s*else\s*\{\s*None\s*\};\s*Trascrizione::nuova\(conn_id, url, tx, cartella\(\), vista\)", ing.group(0)):
    guai.append("%s: in prelogin l'output del terminale va ancora al CM (ingresso non passa da non_presidiato::vista_al_cm(is_prelogin()))" % T)
L = "src/remotek/lasciapassare.rs"
l = codice(L)
if not re.search(r"verifica_con_registro\(stringa, CHIAVE, &Config::get_id\(\), adesso, &file_visti\(\)\)", l):
    guai.append("%s: verifica_login non usa piu' i nonce su file" % L)
reg = re.search(r"pub fn verifica_con_registro\((.*?)\n\}\n", l, re.S)
if not reg or reg.group(1).count("Rifiuto::Riusato") != 2 or "scrivi_visti(percorso, &visti)" not in reg.group(1):
    guai.append("%s: un errore del file dei nonce non vale piu' come nonce gia' visto, o il file non si riscrive" % L)
if "crate::platform::set_path_permission_for_portable_service_shmem_file(percorso)" not in l or "proteggi(&nuovo)?;" not in l:
    guai.append("%s: il file dei nonce non si protegge piu' (solo SYSTEM e Administrators su Windows)" % L)
if re.search(r"static VISTI", l):
    guai.append("%s: i nonce visti tornano in memoria" % L)
print("\n".join(guai))
PY
) || esito_non_presidiato="${esito_non_presidiato:-}"$'\n'"controllo del non presidiato non eseguito: python3 terminato con errore"
if [ -z "$esito_non_presidiato" ]; then
  ok "agente non presidiato solo con remotek-agente = non-presidiato del custom.txt firmato, lasciapassare, terminale e Windows installato; nonce su file (ADR-0028, caso 3)"
else
  while IFS= read -r r; do
    [ -n "$r" ] && errore "$r"
  done <<<"$esito_non_presidiato"
fi

# --- 29. Il terminale da utente col token abbassato parte, o lo dice ---------
# Collaudo di remotek-1.4.9-4, caso 20(d): col token ristretto dell'Administrator
# predefinito l'helper falliva su openpty ("Failed to open PTY") e usciva con
# 0, e il controllante riceveva una chiusura normale. In
# src/remotek/token_terminale.rs `ristretto`, dopo l'integrita' media, passa da
# `proprietario_e_dacl`, che imposta TokenOwner (l'utente di TokenUser) e
# TokenDefaultDacl con gli ACE di `ace_dacl_predefinita` (utente e SYSTEM a
# GENERIC_ALL, sessione di logon a lettura ed esecuzione); se fallisce il token
# si chiude e il terminale si rifiuta. L'helper che fallisce esce con
# HELPER_NON_PARTITO (src/core_main.rs), il servizio ne fa un TerminalError con
# NON_PARTITO in tutti e due i punti che chiudono (`risposta_chiusura`), e
# remotek-cli lo riconosce ed esce con USCITA_NON_PARTITO (125, ne' 0 ne' 1).
# Codice Windows che la CI delle MR non compila. Se python3 fallisce il
# controllo non e' eseguito ed e' un errore.
esito_partenza=$(python3 - <<'PY'
import re
def codice(f):
    return "\n".join(r.split("//", 1)[0] for r in open(f, encoding="utf-8"))
guai = []
T = "src/remotek/token_terminale.rs"
t = codice(T)
ristretti = re.findall(r"^    fn ristretto\(token: HANDLE\) -> ResultType<HANDLE> \{\n(.*?)^    \}$", t, re.M | re.S)
if len(ristretti) != 1 or not re.search(r"if let Err\(e\) = integrita_media\(nuovo\)\.and_then\(\|\(\)\| proprietario_e_dacl\(nuovo\)\) \{\s*chiudi\(nuovo\);\s*return Err\(e\);\s*\}\s*Ok\(nuovo\)\s*$", ristretti[0]):
    guai.append("%s: ristretto non passa piu' da proprietario_e_dacl dopo l'integrita' media, o un suo errore non rifiuta il token" % T)
pd = re.findall(r"^    fn proprietario_e_dacl\(token: HANDLE\) -> ResultType<\(\)> \{\n(.*?)^    \}$", t, re.M | re.S)
if len(pd) != 1:
    guai.append("%s: le definizioni di proprietario_e_dacl sono %d, attesa 1" % (T, len(pd)))
else:
    corpo = pd[0]
    if not re.search(r"informazione\(token, TokenUser\)\?;.*?let proprietario = TOKEN_OWNER \{ Owner: utente \};\s*unsafe \{\s*SetTokenInformation\(\s*token,\s*TokenOwner,\s*&proprietario as \*const _ as \*const c_void,.*?\}\s*\.map_err\([^;]*\)\?;", corpo, re.S):
        guai.append("%s: proprietario_e_dacl non imposta piu' TokenOwner = l'utente del token, o ne ignora l'errore" % T)
    if not re.search(r"for \(chi, maschera\) in ace_dacl_predefinita\(logon\.is_some\(\)\)", corpo) or not re.search(r"let dacl = TOKEN_DEFAULT_DACL \{ DefaultDacl: acl \};\s*unsafe \{\s*SetTokenInformation\(\s*token,\s*TokenDefaultDacl,\s*&dacl as \*const _ as \*const c_void,[^}]*\}\s*\.map_err\([^;]*\)\s*$", corpo, re.S):
        guai.append("%s: proprietario_e_dacl non imposta piu' TokenDefaultDacl con gli ACE di ace_dacl_predefinita, o non ne restituisce l'errore" % T)
ace = re.search(r"pub fn ace_dacl_predefinita\(sessione_logon: bool\) -> Vec<\(Fiduciario, u32\)> \{\n(.*?)\n\}\n", t, re.S)
if not ace or not re.fullmatch(r"\s*let mut ace = vec!\[\s*\(Fiduciario::Utente, GENERIC_ALL\),\s*\(Fiduciario::Sistema, GENERIC_ALL\),\s*\];\s*if sessione_logon \{\s*ace\.push\(\(Fiduciario::SessioneLogon, GENERIC_READ \| GENERIC_EXECUTE\)\);\s*\}\s*ace\s*", ace.group(1)):
    guai.append("%s: ace_dacl_predefinita non e' piu' utente e SYSTEM a GENERIC_ALL e la sessione di logon a lettura ed esecuzione" % T)
M = "src/core_main.rs"
m = codice(M)
if not re.search(r"if let Err\(e\) = crate::server::terminal_helper::run_terminal_helper\(&helper_args\) \{\s*log::error!\([^;]*\);\s*log::logger\(\)\.flush\(\);\s*std::process::exit\(crate::remotek::uscita_terminale::HELPER_NON_PARTITO\);\s*\}", m):
    guai.append("%s: l'helper che fallisce non esce piu' con uscita_terminale::HELPER_NON_PARTITO" % M)
U = "src/remotek/uscita_terminale.rs"
u = codice(U)
if not re.search(r"pub const HELPER_NON_PARTITO: i32 = 0x5254_4B01;", u) or not re.search(r"pub fn risposta_chiusura\(terminal_id: i32, codice: i32\) -> TerminalResponse \{\s*let mut risposta = TerminalResponse::new\(\);\s*if codice == HELPER_NON_PARTITO \{\s*risposta\.set_error\(TerminalError \{\s*terminal_id,\s*message: NON_PARTITO\.to_owned\(\),", u):
    guai.append("%s: risposta_chiusura non fa piu' di HELPER_NON_PARTITO un TerminalError con NON_PARTITO" % U)
S = "src/server/terminal_service.rs"
sv = codice(S)
if sv.count("crate::remotek::uscita_terminale::risposta_chiusura(") != 2 or "set_closed(" in sv:
    guai.append("%s: la chiusura del terminale non passa piu' da uscita_terminale::risposta_chiusura nei due punti (read_outputs e handle_close)" % S)
C = "src/remotek/cli/terminale.rs"
cl = codice(C)
if not re.search(r"Union::Error\(e\) if e\.message == crate::remotek::uscita_terminale::NON_PARTITO => \{\s*Some\(Evento::NonPartito\)\s*\}", cl) or not re.search(r"Evento::NonPartito => \{\s*eprintln!\([^;]*NON_PARTITO\s*\);\s*return Ok\(super::USCITA_NON_PARTITO\);\s*\}", cl):
    guai.append("%s: remotek-cli non riconosce piu' il terminale non partito, o non lo scrive su stderr uscendo con USCITA_NON_PARTITO" % C)
D = "src/remotek/cli/mod.rs"
d = codice(D)
uscita = re.search(r"pub\(crate\) const USCITA_NON_PARTITO: i32 = (\d+);", d)
if not uscita or int(uscita.group(1)) in (0, 1, 2, 255) or "%s se il" % uscita.group(1) not in d:
    guai.append("%s: USCITA_NON_PARTITO manca, coincide con 0, 1, 2 o 255, o l'aiuto non la documenta" % D)
print("\n".join(guai))
PY
) || esito_partenza="${esito_partenza:-}"$'\n'"controllo della partenza del terminale non eseguito: python3 terminato con errore"
if [ -z "$esito_partenza" ]; then
  ok "il token ristretto ha proprietario e DACL di default dell'utente; l'helper non partito arriva al CLI come errore (collaudo 20(d))"
else
  while IFS= read -r r; do
    [ -n "$r" ] && errore "$r"
  done <<<"$esito_partenza"
fi

# --- 30. La stampante remota resta spenta -----------------------------------
# Collaudo di remotek-1.4.9-4 e -5, caso 26: `--server` usciva in ciclo da un
# thread di printer_driver_adapter.dll, binario gia' compilato che non viene
# dai nostri sorgenti. La DLL la carica solo printer_service::init, chiamata
# una volta sola, in src/server.rs, dentro `if stampante::servizio()`, che e'
# sempre falso. Nessuna installazione mette la stampante: `installa` e'
# sempre falso, get_silent_install_options e install_me ci passano, e il
# ramo di install_me senza stampante lancia ancora `--uninstall-remote-printer`
# (toglie quella di una versione precedente); update_me la toglie e non la
# rimette; la pagina di installazione non mostra l'opzione e non la passa.
# Il build non scarica piu' il driver ne' printer_driver_adapter (remotek-client
# #49): nessuna riga non commentata di remotek-build.yml li nomina. E
# hbb_common non stampa piu' la Config con {:?} (REM-2026-009, remotek-hbb-common
# #6: era `log::trace!("{:?}", cfg)` in Config::load_).
# Codice Windows che la CI delle MR non compila. Se python3 fallisce il
# controllo non e' eseguito ed e' un errore.
esito_stampante=$(python3 - <<'PY'
import os, re
def codice(f):
    return "\n".join(r.split("//", 1)[0] for r in open(f, encoding="utf-8"))
guai = []
S = "src/remotek/stampante.rs"
s = codice(S)
if not re.search(r"pub fn servizio\(\) -> bool \{\s*false\s*\}", s):
    guai.append("%s: servizio non e' piu' sempre falso (il servizio della stampante caricherebbe printer_driver_adapter.dll)" % S)
if not re.search(r"pub fn installa\(_richiesta: bool\) -> bool \{\s*false\s*\}", s):
    guai.append("%s: installa non e' piu' sempre falso (un'installazione rimetterebbe la stampante)" % S)
P = "src/server/printer_service.rs"
chiamate = []
for radice, _, file in os.walk("src"):
    for f in file:
        q = os.path.join(radice, f)
        if f.endswith(".rs") and q != P:
            chiamate += [q] * len(re.findall(r"printer_service::init\(", codice(q)))
V = "src/server.rs"
if chiamate != [V] or not re.search(r"if crate::remotek::stampante::servizio\(\) \{\s*match printer_service::init\(", codice(V)):
    guai.append("%s: printer_service::init non e' piu' chiamata una volta sola, in %s dentro `if stampante::servizio()` (chiamata da: %s)" % (P, V, ", ".join(chiamate) or "nessuno"))
W = "src/platform/windows.rs"
w = codice(W)
silenziosa = re.search(r"pub fn get_silent_install_options\(.*?\n\}\n", w, re.S)
if not silenziosa or silenziosa.group(0).count("printer\"") != 1 or not re.search(r"if crate::remotek::stampante::installa\(install_printer\) && is_win_10_or_greater\(\) \{\s*\"desktopicon startmenu printer\"\s*\}", silenziosa.group(0)):
    guai.append("%s: get_silent_install_options puo' restituire `printer` senza passare da stampante::installa" % W)
if not re.search(r"let install_printer =\s*crate::remotek::stampante::installa\(options\.contains\(\"printer\"\)\) && is_win_10_or_greater\(\);", w):
    guai.append("%s: install_me decide la stampante senza stampante::installa" % W)
if not re.search(r"let install_remote_printer = if install_printer \{\s*format!\(\"\\\"\{\}\\\" --install-remote-printer\", &src_exe\)\s*\} else if is_win_10_or_greater\(\) \{\s*format!\(\"\\\"\{\}\\\" --uninstall-remote-printer\", &src_exe\)", w):
    guai.append("%s: install_me senza stampante non lancia piu' --uninstall-remote-printer (l'aggiornamento lascerebbe quella di prima)" % W)
if w.count("--install-remote-printer") != 1:
    guai.append("%s: --install-remote-printer compare %d volte fuori dai commenti, attesa 1 (install_me, dietro stampante::installa): update_me la rimetterebbe" % (W, w.count("--install-remote-printer")))
D = "flutter/lib/desktop/pages/install_page.dart"
d = codice(D)
if re.search(r"Option\(\s*printer\b", d) or "' printer'" in d:
    guai.append("%s: la pagina di installazione mostra di nuovo l'opzione della stampante o la passa negli argomenti" % D)
B = "libs/hbb_common/src/config.rs"
if not os.path.isfile(B):
    guai.append("%s: manca (submodule non inizializzato): la stampa della Config nel log non e' controllata" % B)
else:
    b = "\n".join(r.rstrip("\n").split("//", 1)[0] for r in open(B, encoding="utf-8"))
    # REM-2026-009: nessuna stampa con {:?} della Config (chiave privata, salt,
    # enc_id, password del PC). Si guardano le macro di log e di formato il cui
    # testo ha un {:?} (o {:#?}, {nome:?}) e nomina cfg o una delle tre Config.
    stampa = re.compile(r"\b(?:log::)?(?:trace|debug|info|warn|error|println|eprintln|print|eprint|format|write|writeln)!\((.*?)\);", re.S)
    debug = re.compile(r"\{[A-Za-z_0-9]*:#?\?\}")
    config = re.compile(r"\b(?:cfg|config|CONFIG2?|LOCAL_CONFIG|Config2?|LocalConfig)\b")
    for m in stampa.finditer(b):
        if debug.search(m.group(1)) and config.search(m.group(1)):
            riga = b.count("\n", 0, m.start()) + 1
            guai.append("%s:%d: una stampa con {:?} di cfg o di una Config/Config2/LocalConfig (REM-2026-009: porterebbe nel log chiave privata, salt, enc_id e password del PC)" % (B, riga))
F = ".github/workflows/remotek-build.yml"
if not os.path.isfile(F):
    guai.append("%s: manca: lo scaricamento della stampante remota non e' controllato" % F)
else:
    for n, r in enumerate(open(F, encoding="utf-8"), 1):
        if re.search(r"printer_driver_adapter|rustdesk_printer_driver", r.split("#", 1)[0], re.I):
            guai.append("%s:%d: il build scarica di nuovo il driver o printer_driver_adapter della stampante remota (binari gia' compilati di rustdesk/hbb_common, caso 26)" % (F, n))
print("\n".join(guai))
PY
) || esito_stampante="${esito_stampante:-}"$'\n'"controllo della stampante remota non eseguito: python3 terminato con errore"
if [ -z "$esito_stampante" ]; then
  ok "stampante remota spenta: printer_driver_adapter.dll mai caricata ne' scaricata dal build, nessuna installazione la mette (collaudo 26); Config mai nel log (REM-2026-009)"
else
  while IFS= read -r r; do
    [ -n "$r" ] && errore "$r"
  done <<<"$esito_stampante"
fi

# --- 31. Il lasciapassare da utente non da' mai l'amministratore -----------
# ADR-0033: il PC accetta anche il `v` = 2 exec, col modo `amministratore` o
# `utente`. In src/server/connection.rs nessuna decisione torna a
# `lasciapassare.is_some()`: la scelta del cliente e SYSTEM decidono con
# `lasciapassare::amministratore`, il senza clic con
# `non_presidiato::senza_clic_per` (solo da amministratore, e solo cio' che
# l'elenco firmato lascia entrare: passo 7), la finestra del caso 2 con `scelta_terminale::richiesta`,
# che controlla il modo; l'audit manda il nonce di ogni lasciapassare valido.
esito_modo=$(python3 - <<'PY'
import re
def codice(f):
    return "\n".join(r.split("//", 1)[0] for r in open(f, encoding="utf-8"))
guai = []
C = "src/server/connection.rs"
c = codice(C)
# ADR-0039: l'unica eccezione e' la stringa tolta dal login, per il login
# ripetuto (sez. 40), che non decide il modo.
if re.search(r"lasciapassare\s*\.\s*is_some\s*\(", c.replace("let con_lasciapassare = lasciapassare.is_some();", "", 1)):
    guai.append("%s: una decisione col lasciapassare usa di nuovo is_some(): il modo utente darebbe l'amministratore" % C)
AMM = r"crate::remotek::lasciapassare::amministratore\((?:self|conn)\.lasciapassare\.as_ref\(\)\)"
for nome, attese in (("scelta_terminale::scelta", 1), ("scelta_terminale::come_amministratore", 3), ("scelta_terminale::rifiuto", 1)):
    chiamate = re.findall(r"%s\(\s*([^,]*)," % re.escape(nome), c)
    buone = [a for a in chiamate if re.fullmatch(AMM, a.strip())]
    if len(chiamate) != attese or len(buone) != attese:
        guai.append("%s: %s non decide col modo amministratore (chiamate: %s)" % (C, nome, " | ".join(a.strip() for a in chiamate)))
senza = re.findall(r"non_presidiato::senza_clic\(\s*crate::remotek::non_presidiato::abilitato\(\),\s*(.*?),\s*crate::remotek::non_presidiato::connessione\(&self\.lr\),", c, re.S)
if len(senza) != 3 or any(re.sub(r",\)", ")", re.sub(r"\s", "", a)) != "crate::remotek::non_presidiato::senza_clic_per(self.lasciapassare.as_ref())" for a in senza):
    guai.append("%s: senza_clic non passa da non_presidiato::senza_clic_per (chiamate: %s)" % (C, " | ".join(" ".join(a.split()) for a in senza)))
if not re.search(r"lasciapassare::audit\(\s*&mut audit,\s*self\.lasciapassare\.as_ref\(\),", c):
    guai.append("%s: l'audit non manda piu' il nonce di ogni lasciapassare valido" % C)
L = "src/remotek/lasciapassare.rs"
l = codice(L)
# ADR-0036 e ADR-0039: tunnel e schermo non danno mai l'amministratore.
if not re.search(r"pub fn amministratore\(valido: Option<&Valido>\) -> bool \{\s*valido\.is_some_and\(\|v\| \{\s*v\.modo == Modo::Amministratore && matches!\(v\.capacita, Capacita::Terminale \| Capacita::Exec\)\s*\}\)\s*\}", l):
    guai.append("%s: amministratore non guarda piu' solo il modo amministratore" % L)
N = "src/remotek/non_presidiato.rs"
# ADR-0036: il tunnel esce prima, solo col nome `tunnel` e tutte le sue porte
# nell'elenco firmato; terminale ed exec solo da amministratore. ADR-0039: lo
# schermo esce per primo, solo col nome `schermo` nell'elenco firmato.
if not re.search(r"pub fn ammesso_senza_clic\(valido: Option<&Valido>, elenco: &Elenco, porte: &Porte\) -> Ammesso \{\s*if let Some\(Capacita::Schermo \{ \.\. \}\) = valido\.map\(\|v\| &v\.capacita\) \{\s*return if matches!\(elenco, Elenco::Nomi\(nomi\) if nomi\.contains\(\"schermo\"\)\) \{\s*Ammesso::Schermo\s*\} else \{\s*Ammesso::No\s*\};\s*\}\s*if let Some\(Capacita::Tunnel \{ porte: chieste, \.\. \}\) = valido\.map\(\|v\| &v\.capacita\) \{\s*let nominato = matches!\(elenco, Elenco::Nomi\(nomi\) if nomi\.contains\(\"tunnel\"\)\);\s*let elencate =\s*matches!\(porte, Porte::Elenco\(ammesse\) if chieste\.iter\(\)\.all\(\|p\| ammesse\.contains\(p\)\)\);\s*return if nominato && elencate \{\s*Ammesso::Tunnel\s*\} else \{\s*Ammesso::No\s*\};\s*\}\s*let Some\(v\) = valido\.filter\(\|v\| v\.modo == Modo::Amministratore\) else \{\s*return Ammesso::No;\s*\};", codice(N)):
    guai.append("%s: ammesso_senza_clic non vale piu' solo per il lasciapassare da amministratore, o il tunnel non vuole piu' il nome e tutte le porte nell'elenco firmato" % N)
S = "src/remotek/scelta_terminale.rs"
if not re.search(r"if !terminale \|\| !pc\.amministratore\(\) \|\| !lasciapassare::amministratore\(valido\) \{\s*return None;", codice(S)):
    guai.append("%s: la finestra del caso 2 non e' piu' solo per il lasciapassare da amministratore" % S)
print("\n".join(guai))
PY
) || esito_modo="${esito_modo:-}"$'\n'"controllo del modo del lasciapassare non eseguito: python3 terminato con errore"
if [ -z "$esito_modo" ]; then
  ok "il lasciapassare da utente non apre la finestra del caso 2, SYSTEM ne' il senza clic di terminale ed exec; il tunnel mai SYSTEM (ADR-0033, ADR-0036)"
else
  while IFS= read -r r; do
    [ -n "$r" ] && errore "$r"
  done <<<"$esito_modo"
fi

# --- 32. Exec senza pseudo-console, coi figli nel Job ---------------------
# ADR-0033 passo 2: col lasciapassare di exec l'OpenTerminal non apre la
# ConPTY: in src/server/terminal_service.rs `handle_action` passa la sessione
# di exec a src/remotek/exec.rs prima di ogni ramo del terminale, e cosi'
# `read_outputs`; l'helper (src/server/terminal_helper.rs) in modo exec esce
# prima di `openpty`. Su Windows lo script e i suoi figli stanno in un Job object
# con KILL_ON_JOB_CLOSE; exec non avvia processi con un token ne' sospesi:
# l'identita' resta quella del servizio o dell'helper di upstream.
# La chiave del riquadro dello script (vista_cm.rs e remotek_terminale_cm.dart)
# e' la stessa nei due file, e cosi' il terminal_id di stderr (exec.rs e
# remotek_terminale_cm.dart).
esito_exec=$(python3 - <<'PY'
import re
def codice(f):
    return "\n".join(r.split("//", 1)[0] for r in open(f, encoding="utf-8"))
guai = []
E = "src/remotek/exec.rs"
e = codice(E)
if "JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE" not in e:
    guai.append("%s: manca JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE (i figli dello script sopravviverebbero alla chiusura)" % E)
for vietato in ("CREATE_SUSPENDED", "CreateProcessAsUser", "DuplicateToken", "portable_pty", "CreatePseudoConsole"):
    if vietato in e:
        guai.append("%s: c'e' %s (exec non avvia processi con token, sospesi o con una pseudo-console)" % (E, vietato))
T = "src/server/terminal_service.rs"
t = codice(T)
if not re.search(r"if let Some\(e\) = service\.lock\(\)\.unwrap\(\)\.exec\.as_mut\(\) \{\s*#\[cfg\(target_os = \"windows\"\)\]\s*return Ok\(e\.azione\(action, self\.user_token\)\);\s*#\[cfg\(not\(target_os = \"windows\"\)\)\]\s*return Ok\(e\.azione\(action, None\)\);\s*\}\s*match &action\.union \{", t):
    guai.append("%s: handle_action non passa la sessione di exec a exec.rs prima dei rami del terminale (aprirebbe la ConPTY)" % T)
if not re.search(r"if let Some\(e\) = service\.lock\(\)\.unwrap\(\)\.exec\.as_mut\(\) \{\s*return e\.leggi\(\);\s*\}", t):
    guai.append("%s: read_outputs non legge la sessione di exec da exec.rs" % T)
H = "src/server/terminal_helper.rs"
h = codice(H)
ramo = re.search(r"if args\.get\(5\)\.map\(String::as_str\) == Some\(crate::remotek::exec::ARG_HELPER\) \{\s*let codice = crate::remotek::exec::helper\(input_pipe, output_pipe\);\s*log::logger\(\)\.flush\(\);\s*std::process::exit\(codice\);\s*\}", h)
pty = h.find("pty_system.openpty(")
if not ramo or pty < 0 or ramo.start() > pty:
    guai.append("%s: run_terminal_helper non esce dal modo exec prima di aprire la ConPTY" % H)
# Il riquadro dello script ha la stessa chiave in Rust e in Dart, fuori dagli
# int32 del terminal_id: se una cambia senza l'altra, lo script non si vede.
for f, riga in (("src/remotek/vista_cm.rs", "pub const RIQUADRO_SCRIPT: i64 = i32::MIN as i64 - 1;"),
                ("flutter/lib/desktop/pages/remotek_terminale_cm.dart", "const _riquadroScript = -2147483649;")):
    if riga not in open(f, encoding="utf-8").read().splitlines():
        guai.append("%s: manca `%s` (la chiave del riquadro dello script deve restare uguale in vista_cm.rs e remotek_terminale_cm.dart)" % (f, riga))
# Lo stesso per stderr di exec: il riquadro col titolo "Errore" nel CM.
for f, riga in (("src/remotek/exec.rs", "pub const TERMINAL_ID_STDERR: i32 = -2;"),
                ("flutter/lib/desktop/pages/remotek_terminale_cm.dart", "const _riquadroStderr = -2;")):
    if riga not in open(f, encoding="utf-8").read().splitlines():
        guai.append("%s: manca `%s` (il terminal_id di stderr deve restare uguale in exec.rs e remotek_terminale_cm.dart)" % (f, riga))
print("\n".join(guai))
PY
) || esito_exec="${esito_exec:-}"$'\n'"controllo di exec non eseguito: python3 terminato con errore"
if [ -z "$esito_exec" ]; then
  ok "exec non apre la ConPTY e chiude i figli col Job object, senza token ne' partenze sospese; riquadri dello script e di stderr uguali in Rust e Dart (ADR-0033)"
else
  while IFS= read -r r; do
    [ -n "$r" ] && errore "$r"
  done <<<"$esito_exec"
fi

# --- 33. Senza clic solo cio' che il custom.txt firmato elenca --------------
# ADR-0033, passo 7: sul server non presidiato entra senza clic solo cio' che
# la chiave `remotek-agente-capacita` del custom.txt firmato elenca, letta solo
# da HARD_SETTINGS (lock non preso = malformata); senza la chiave solo il
# terminale, con la chiave malformata niente. I tre punti di
# src/server/connection.rs decidono tutti con `non_presidiato::senza_clic_per`;
# le tre costanti stanno ciascuna su una riga, come le legge lo strumento di
# firma. Il tunnel (ADR-0036) entra senza clic solo col nome `tunnel` e tutte
# le sue porte in `remotek-agente-porte`, letta anch'essa solo da
# HARD_SETTINGS, con la riga ERROR se malformata. Se un merge di upstream li
# cambia, qui si ferma.
esito_elenco=$(python3 - <<'PY'
import re
def codice(f):
    return "\n".join(r.split("//", 1)[0] for r in open(f, encoding="utf-8"))
guai = []
C = "src/server/connection.rs"
c = codice(C)
PER = r"crate::remotek::non_presidiato::senza_clic_per\(\s*self\.lasciapassare\.as_ref\(\),?\s*\)"
punti = re.findall(r"crate::remotek::non_presidiato::senza_clic\(\s*crate::remotek::non_presidiato::abilitato\(\),\s*%s,\s*crate::remotek::non_presidiato::connessione\(&self\.lr\),\s*crate::remotek::scelta_terminale::windows_installato\(\),?\s*\)" % PER, c)
if len(punti) != 3 or c.count("non_presidiato::senza_clic_per(") != 3:
    guai.append("%s: i tre senza_clic (rifiuto da prelogin, login, fill_terminal_user_token) non decidono tutti con non_presidiato::senza_clic_per(self.lasciapassare.as_ref())" % C)
N = "src/remotek/non_presidiato.rs"
righe = open(N, encoding="utf-8").read().splitlines()
for riga in ('pub const CHIAVE_CAPACITA: &str = "remotek-agente-capacita";',
             'pub const CAPACITA: [&str; 5] = ["terminale", "exec", "file", "tunnel", "schermo"];',
             'pub const CHIAVE_PORTE: &str = "remotek-agente-porte";'):
    if riga not in righe:
        guai.append("%s: manca la riga `%s` (lo strumento di firma la legge cosi')" % (N, riga))
n = codice(N)
if not re.search(r"pub fn elenco\(\) -> Elenco \{\s*match HARD_SETTINGS\.read\(\) \{\s*Ok\(fisse\) => elenco_da\(&fisse\),\s*Err\(_\) => Elenco::Malformato,\s*\}\s*\}", n):
    guai.append("%s: l'elenco non si legge piu' solo da HARD_SETTINGS, o il lock non preso non vale come malformato" % N)
if not re.search(r"Elenco::Assente => v\.capacita == Capacita::Terminale,\s*Elenco::Nomi\(nomi\) => nomi\.contains\(nome\),\s*Elenco::Malformato => false,", n):
    guai.append("%s: ammesso_senza_clic non da' piu' senza la chiave solo il terminale, con la chiave i nomi elencati, malformata niente" % N)
if "super::non_presidiato::segnala_elenco_malformato();" not in codice("src/remotek/lasciapassare.rs"):
    guai.append("src/remotek/lasciapassare.rs: verifica_login non segnala piu' la chiave remotek-agente-capacita malformata")
if not re.search(r"pub fn porte\(\) -> Porte \{\s*match HARD_SETTINGS\.read\(\) \{\s*Ok\(fisse\) => porte_da\(&fisse\),\s*Err\(_\) => Porte::Malformato,\s*\}\s*\}", n):
    guai.append("%s: le porte del tunnel non si leggono piu' solo da HARD_SETTINGS, o il lock non preso non vale come malformato" % N)
if not re.search(r"pub fn senza_clic_per\(valido: Option<&Valido>\) -> Ammesso \{\s*ammesso_senza_clic\(valido, &elenco\(\), &porte\(\)\)\s*\}", n):
    guai.append("%s: senza_clic_per non decide piu' con l'elenco e le porte di HARD_SETTINGS" % N)
if "super::non_presidiato::segnala_porte_malformate();" not in codice("src/remotek/lasciapassare.rs"):
    guai.append("src/remotek/lasciapassare.rs: verifica_login non segnala piu' la chiave remotek-agente-porte malformata")
print("\n".join(guai))
PY
) || esito_elenco="${esito_elenco:-}"$'\n'"controllo dell'elenco senza clic non eseguito: python3 terminato con errore"
if [ -z "$esito_elenco" ]; then
  ok "senza clic solo cio' che remotek-agente-capacita del custom.txt firmato elenca, il tunnel solo verso le porte di remotek-agente-porte, nei tre punti di connection.rs; costanti su una riga (ADR-0033, passo 7; ADR-0036)"
else
  while IFS= read -r r; do
    [ -n "$r" ] && errore "$r"
  done <<<"$esito_elenco"
fi

# --- 34. Il CM resta visibile col terminale e mostra la fine -------------
# ADR-0021 regola 6, ADR-0028 caso 3 (collaudo 26(a) e 28(b)): con un cliente
# terminale nel CM, ne' il timer dei 3 secondi di `_addTab` ne' "Accept",
# "Elevate" e "Accept and Elevate" minimizzano il CM; `on_close` sceglie fra
# `Disconnected` e `Close` con `vista_cm::scheda_resta` (sessione terminale
# autorizzata, non chiusa dal CM) e manda il dato da `trascrizione::fine_al_cm`,
# dietro all'output della vista; la chiusura dal CM si segna in `chiusa_dal_cm`.
# Un merge di upstream che riporta una di queste righe a com'era le perderebbe
# senza errore: il CM sparirebbe di nuovo, o la riga di fine di exec.
esito_cm=$(python3 - <<'PY'
import re
def codice(f):
    return "\n".join(r.split("//", 1)[0] for r in open(f, encoding="utf-8"))
guai = []
# ADR-0036: anche col tunnel dell'agente (remotekTieneIlCm).
TERM = r"!(?:_clients|model\.clients)\.any\(\(c\) => remotekTieneIlCm\(c\.type_\(\) == ClientType\.terminal, c\.remotek\)\)"
SM = "flutter/lib/models/server_model.dart"
sm = codice(SM)
if not re.search(r"cmHiddenTimer = Timer\(const Duration\(seconds: 3\), \(\) \{\s*if \(!hideCm && " + TERM + r"\) windowManager\.minimize\(\);", sm):
    guai.append("%s: il timer dei 3 secondi di _addTab minimizza il CM anche con un cliente terminale (collaudo 26(a))" % SM)
if len(re.findall(r"windowManager\.minimize\(\)", sm)) != 1:
    guai.append("%s: c'e' un altro windowManager.minimize() oltre a quello del timer di _addTab: va visto se nasconde il terminale" % SM)
SP = "flutter/lib/desktop/pages/server_page.dart"
sp = codice(SP)
tutti = len(re.findall(r"windowManager\.minimize\(\)", sp))
protetti = len(re.findall(r"if \(" + TERM + r"\) \{\s*windowManager\.minimize\(\);\s*\}", sp))
if tutti != 3 or protetti != 3:
    guai.append("%s: \"Accept\", \"Elevate\" e \"Accept and Elevate\" devono minimizzare solo senza clienti terminale (minimize: %d, con la condizione: %d, attesi 3 e 3)" % (SP, tutti, protetti))
C = "src/server/connection.rs"
c = codice(C)
chiusura = re.search(r"async fn on_close\(&mut self, reason: &str, lock: bool\) \{(.*?)\n    \}\n", c, re.S)
if not chiusura:
    guai.append("%s: on_close non trovata" % C)
else:
    corpo = chiusura.group(1)
    if not re.search(r"let data = if crate::remotek::vista_cm::scheda_resta\(self\.terminal, self\.authorized, self\.chiusa_dal_cm, self\.chat_unanswered, self\.file_transferred, cfg!\(feature = \"flutter\"\)\) \{\s*ipc::Data::Disconnected\s*\} else \{\s*ipc::Data::Close\s*\};", corpo):
        guai.append("%s: on_close non sceglie Disconnected o Close con vista_cm::scheda_resta(self.terminal, self.authorized, self.chiusa_dal_cm, ...)" % C)
    if "crate::remotek::trascrizione::fine_al_cm(&mut self.trascrizione, &self.tx_to_cm, data);" not in corpo:
        guai.append("%s: on_close non manda il dato di fine da trascrizione::fine_al_cm (la riga di fine di exec arriverebbe dopo, collaudo 28(b))" % C)
    if re.search(r"self\.tx_to_cm\.send\(\s*data\s*\)", corpo):
        guai.append("%s: on_close manda di nuovo il dato di fine direttamente su tx_to_cm" % C)
if not re.search(r"ipc::Data::Close => \{\s*conn\.chat_unanswered = false;\s*conn\.file_transferred = false;\s*conn\.chiusa_dal_cm = true;", c):
    guai.append("%s: il ramo ipc::Data::Close del ciclo del CM non segna chiusa_dal_cm" % C)
if len(re.findall(r"chiusa_dal_cm = true", c)) > 1:
    guai.append("%s: chiusa_dal_cm diventa vero fuori dal ramo ipc::Data::Close del ciclo del CM" % C)
print("\n".join(guai))
PY
) || esito_cm="${esito_cm:-}"$'\n'"controllo del CM col terminale non eseguito: python3 terminato con errore"
if [ -z "$esito_cm" ]; then
  ok "il CM non si minimizza con un cliente terminale; on_close passa da scheda_resta e fine_al_cm (ADR-0021 regola 6, ADR-0028 caso 3)"
else
  while IFS= read -r r; do
    [ -n "$r" ] && errore "$r"
  done <<<"$esito_cm"
fi

# --- 35. Lo script di exec nella finestra della scelta ----------------------
# ADR-0035: lo script di exec arriva nel login, si controlla li' prima che il
# CM riceva `Data::Login`, va al CM con `scelta_terminale::agente` e alla
# creazione di `exec::Esecuzione`, che esegue solo quello; il CM lo mostra
# sopra i pulsanti della richiesta, in tutti e due i rami di
# `buildUnAuthorized`. Un merge di upstream che toglie una di queste chiamate
# farebbe tornare il cliente ad accettare senza vedere lo script, o il PC a
# eseguire uno script diverso.
esito_script=$(python3 - <<'PY'
import re
def codice(f):
    return "\n".join(r.split("//", 1)[0] for r in open(f, encoding="utf-8"))
guai = []
C = "src/server/connection.rs"
c = codice(C)
login = c.find("crate::remotek::script_al_login::al_login(lasciapassare,")
cm = c.find("self.try_start_cm(lr.my_id")
if login < 0:
    guai.append("%s: il login del terminale non passa da script_al_login::al_login" % C)
elif cm < 0 or login > cm:
    guai.append("%s: script_al_login::al_login non viene prima di try_start_cm (Data::Login al CM)" % C)
if not re.search(r"Err\(rifiuto\) => \{\s*log::warn!\([^;]*\);\s*self\.send_login_error\(rifiuto\)\.await;\s*sleep\(1\.\)\.await;\s*return false;\s*\}", c):
    guai.append("%s: un rifiuto di script_al_login::al_login non chiude il login con send_login_error" % C)
if not re.search(r"crate::remotek::scelta_terminale::agente\(\s*self\.lasciapassare\.as_ref\(\),\s*self\.terminal,\s*crate::remotek::scelta_terminale::pc\(\),\s*self\.script_mostrato\.as_deref\(\),?\s*\)", c):
    guai.append("%s: lo script del login non va al CM (scelta_terminale::agente)" % C)
if not re.search(r"terminal_service::new\([^;]*\bexec,\s*self\.script_mostrato\.clone\(\),?\s*\)\);", c):
    guai.append("%s: lo script del login non arriva alla creazione dell'exec (terminal_service::new)" % C)
T = "src/server/terminal_service.rs"
if "s.exec = exec.then(|| crate::remotek::exec::Esecuzione::nuova(script_mostrato));" not in codice(T):
    guai.append("%s: Esecuzione::nuova non riceve lo script mostrato al cliente" % T)
SP = "flutter/lib/desktop/pages/server_page.dart"
sp = codice(SP)
ramo = re.search(r"buildUnAuthorized\(BuildContext context\) \{(.*?)\n  \}\n", sp, re.S)
if not ramo or len(re.findall(r"return remotekConScript\(client\.remotek, ", ramo.group(1))) != 2:
    guai.append("%s: buildUnAuthorized non mostra lo script sopra i pulsanti in tutti e due i rami (remotekConScript)" % SP)
print("\n".join(guai))
PY
) || esito_script="${esito_script:-}"$'\n'"controllo dello script nella scelta non eseguito: python3 terminato con errore"
if [ -z "$esito_script" ]; then
  ok "lo script di exec si controlla al login prima del CM, si mostra nella richiesta ed e' l'unico eseguito (ADR-0035)"
else
  while IFS= read -r r; do
    [ -n "$r" ] && errore "$r"
  done <<<"$esito_script"
fi

# --- 36. Il tunnel dell'agente: solo 127.0.0.1, solo porte firmate ----------
# ADR-0036: col lasciapassare valido di tunnel il PC non usa il port forward
# di upstream (`connect_port_forward_if_needed` prende il tunnel prima di
# `TcpStream::connect(&addr)`, `try_port_forward_loop` lo passa a
# `tunnel::servi_pc`); un login di port forward con un lasciapassare non
# valido o non di tunnel e' rifiutato, mai ricade su upstream; il PC si
# collega a 127.0.0.1 solo alle porte del lasciapassare
# (`tunnel::indirizzo_ammesso`, unico produttore degli indirizzi di
# `Azione::Collega`; le altre macchine, ADR-0037, solo dalla sez. 37); un tunnel nel login del terminale non vale; handle_hash
# manda il lasciapassare solo per il port forward di remotek-cli e il PC lo
# toglie solo dal login del tunnel (host vuoto e porta 0), mai dal port
# forward dei tecnici con la "Password del SO"; il PC
# dichiara `remotek_tunnel`; il CM mostra la richiesta sopra i pulsanti.
esito_tunnel=$(python3 - <<'PY'
import re
def codice(f):
    return "\n".join(r.split("//", 1)[0] for r in open(f, encoding="utf-8"))
guai = []
C = "src/server/connection.rs"
c = codice(C)
if not re.search(r"port_forward_socket: Option<crate::remotek::tunnel::Inoltro>,", c):
    guai.append("%s: port_forward_socket non e' piu' tunnel::Inoltro" % C)
ramo = re.search(r"Some\(login_request::Union::PortForward\(mut pf\)\) => \{(.*?)\n                \}\n", c, re.S)
if not ramo or not re.search(r"match crate::remotek::tunnel::login_port_forward\(lasciapassare, &pf\.host, pf\.port, \|l\| \{\s*crate::remotek::lasciapassare::verifica_login\(l, &self\.lr\.my_id\)\s*\}\) \{\s*crate::remotek::tunnel::LoginPortForward::Tunnel\(v\) => \{\s*self\.port_forward_address = crate::remotek::tunnel::descrizione\(&v\);\s*self\.lasciapassare = Some\(v\);\s*\}\s*crate::remotek::tunnel::LoginPortForward::Rifiuto => \{\s*self\.send_login_error\(crate::remotek::tunnel::RIFIUTO_LOGIN\)\.await;\s*sleep\(1\.\)\.await;\s*return false;\s*\}\s*crate::remotek::tunnel::LoginPortForward::Upstream => \{\s*let \(addr, _is_rdp\) = Self::normalize_port_forward_target\(&mut pf\);", ramo.group(1)):
    guai.append("%s: il login di port forward non passa da tunnel::login_port_forward (tunnel, rifiuto, upstream)" % C)
collega = re.search(r"async fn connect_port_forward_if_needed\(&mut self\) -> bool \{(.*?)\n    \}\n", c, re.S)
if not collega or not re.search(r"if let Some\(tunnel\) = crate::remotek::tunnel::del_lasciapassare\(self\.lasciapassare\.as_ref\(\)\) \{\s*self\.port_forward_socket = Some\(crate::remotek::tunnel::Inoltro::Tunnel\(tunnel\)\);\s*return true;\s*\}\s*let mut pf = pf\.clone\(\);", collega.group(1)):
    guai.append("%s: connect_port_forward_if_needed non prende il tunnel prima del collegamento di upstream" % C)
if len(re.findall(r"TcpStream::connect\(", c)) != 1:
    guai.append("%s: TcpStream::connect deve restare solo quello di upstream in connect_port_forward_if_needed" % C)
if not re.search(r"let forward = match self\.port_forward_socket\.take\(\) \{\s*Some\(crate::remotek::tunnel::Inoltro::Tunnel\(tunnel\)\) => \{\s*let \(id, test_delay\) = \(self\.inner\.id, self\.last_test_delay\.is_some\(\)\);\s*return crate::remotek::tunnel::servi_pc\(&mut self\.stream, tunnel, rx_from_cm, id, &self\.lr\.my_id, test_delay\)\.await;", c):
    guai.append("%s: try_port_forward_loop non passa il tunnel a tunnel::servi_pc" % C)
if not re.search(r"script_al_login::al_login\(lasciapassare, \|l\| \{\s*crate::remotek::lasciapassare::per_il_terminale\(crate::remotek::lasciapassare::verifica_login\(l, &self\.lr\.my_id\), &self\.lr\.my_id\)\s*\}\)", c):
    guai.append("%s: il login del terminale accetta un lasciapassare di tunnel (per_il_terminale)" % C)
T = "src/remotek/tunnel.rs"
# Senza i test, che si collegano anche altrove.
t = codice(T).split("#[cfg(test)]")[0]
# ADR-0037: un indirizzo diverso da 127.0.0.1 lo controlla la sez. 37.
if not re.search(r"pub fn indirizzo_ammesso\(\s*indirizzo: Ipv4Addr,\s*porta: u16,\s*ammesse: &\[u16\],\s*destinazioni: &\[SocketAddrV4\],\s*\) -> Result<SocketAddr, ErroreFlusso> \{\s*if indirizzo != Ipv4Addr::LOCALHOST \{[\s\S]*?\n    \}\n\s*if porta == 0 \|\| !ammesse\.contains\(&porta\) \{\s*return Err\(ErroreFlusso::PortaNonAmmessa\);\s*\}\s*Ok\(SocketAddr::from\(\(Ipv4Addr::LOCALHOST, porta\)\)\)\s*\}", t):
    guai.append("%s: indirizzo_ammesso non da' solo 127.0.0.1 e le porte del lasciapassare" % T)
if len(re.findall(r"Azione::Collega \{ flusso, indirizzo \}", t)) != 2 or not re.search(r"match indirizzo_ammesso\(indirizzo, porta, porte, destinazioni\) \{\s*Ok\(indirizzo\) => \{\s*self\.flussi\.insert\(flusso, Conto::nuovo\(\)\);\s*Ok\(Azione::Collega \{ flusso, indirizzo \}\)", t):
    guai.append("%s: Azione::Collega nasce fuori da indirizzo_ammesso" % T)
if len(re.findall(r"TcpStream::connect\(", t)) != 1 or "TcpStream::connect(indirizzo)" not in t:
    guai.append("%s: il PC si collega con altro che l'indirizzo di Azione::Collega" % T)
if not re.search(r"pub fn forma_del_tunnel\(host: &str, porta: i32\) -> bool \{\s*host\.is_empty\(\) && porta == 0\s*\}", t):
    guai.append("%s: forma_del_tunnel non e' piu' host vuoto e porta 0" % T)
L = "src/remotek/lasciapassare.rs"
if not re.search(r"Some\(login_request::Union::PortForward\(pf\)\)\s*if super::tunnel::forma_del_tunnel\(&pf\.host, pf\.port\) =>\s*\{\s*false\s*\}", codice(L)):
    guai.append("%s: togli prende la password anche dal port forward dei tecnici (host e porta veri)" % L)
if "set_raw" in t:
    guai.append("%s: il tunnel chiama set_raw: perderebbe cifratura e confini dei messaggi" % T)
if not re.search(r"pub fn login_del_tunnel\(lc: &crate::client::LoginConfigHandler\) -> bool \{\s*lc\.conn_type == hbb_common::rendezvous_proto::ConnType::PORT_FORWARD\s*&& !lc\.remotek_lasciapassare\.is_empty\(\)\s*&& lc\.port_forward\.0\.is_empty\(\)\s*&& lc\.port_forward\.1 == 0\s*\}", t):
    guai.append("%s: login_del_tunnel non vale solo per il port forward col lasciapassare di remotek-cli, host vuoto e porta 0" % T)
D = "src/remotek/dichiarazione.rs"
if not re.search(r'pub const CHIAVE_TUNNEL: &str = "remotek_tunnel";', codice(D)) or "m.insert(CHIAVE_TUNNEL.to_owned(), Value::Bool(true));" not in codice(D):
    guai.append("%s: il PC non dichiara remotek_tunnel" % D)
SP = "flutter/lib/desktop/pages/server_page.dart"
sp = codice(SP)
if not re.search(r"final showAccept = model\.approveMode != 'password';\s*return remotekConScript\(client\.remotek, Column\(\s*mainAxisAlignment: MainAxisAlignment\.end,\s*children: \[\s*\.\.\.remotekRichiestaTunnel\(client\.remotek\),", sp):
    guai.append("%s: buildUnAuthorized non mostra la richiesta del tunnel sopra i pulsanti" % SP)
if "if (client.type_() == ClientType.terminal || remotekTunnel(client.remotek) != null)" not in sp:
    guai.append("%s: la scheda del cliente non dice \"Tunnel\"" % SP)
print("\n".join(guai))
PY
) || esito_tunnel="${esito_tunnel:-}"$'\n'"controllo del tunnel non eseguito: python3 terminato con errore"
if [ -z "$esito_tunnel" ]; then
  ok "tunnel dell'agente: solo 127.0.0.1 e porte firmate, nessun ritorno al port forward di upstream col lasciapassare sbagliato, dichiarato, richiesta nel CM (ADR-0036)"
else
  while IFS= read -r r; do
    [ -n "$r" ] && errore "$r"
  done <<<"$esito_tunnel"
fi

# --- 37. Il tunnel verso altre macchine solo dal custom.txt firmato --------
# ADR-0037: un indirizzo diverso da 127.0.0.1 il PC lo raggiunge solo se la
# chiave `remotek-agente-destinazioni` del custom.txt firmato lo elenca, con
# la porta, e la porta sta fra quelle del lasciapassare. La costante sta su
# una riga (lo strumento di firma la legge cosi'); la chiave si legge solo
# da HARD_SETTINGS (lock non preso = malformata) e da nessun altro punto del
# codice; `indirizzo_ammesso` ammette un indirizzo diverso da 127.0.0.1 solo
# dalle destinazioni della sessione (`destinazioni::della_sessione`, che il
# PC prende all'autorizzazione in `del_lasciapassare` e passa al ciclo da
# `servi_pc`); il PC si collega solo da `servi_pc`, con l'indirizzo di
# `Azione::Collega`, senza nomi ne' risoluzioni; la chiave malformata da' la
# riga ERROR da `verifica_login`; il PC dichiara `remotek_tunnel_destinazioni`.
esito_destinazioni=$(python3 - <<'PY'
import os, re
def codice(f):
    return "\n".join(r.split("//", 1)[0] for r in open(f, encoding="utf-8"))
guai = []
D = "src/remotek/destinazioni.rs"
if 'pub const CHIAVE_DESTINAZIONI: &str = "remotek-agente-destinazioni";' not in open(D, encoding="utf-8").read().splitlines():
    guai.append("%s: manca la riga `pub const CHIAVE_DESTINAZIONI: &str = \"remotek-agente-destinazioni\";` (lo strumento di firma la legge cosi')" % D)
d = codice(D).split("#[cfg(test)]")[0]
if not re.search(r"pub fn destinazioni\(\) -> Destinazioni \{\s*match HARD_SETTINGS\.read\(\) \{\s*Ok\(fisse\) => destinazioni_da\(&fisse\),\s*Err\(_\) => Destinazioni::Malformato,\s*\}\s*\}", d):
    guai.append("%s: le destinazioni non si leggono piu' solo da HARD_SETTINGS, o il lock non preso non vale come malformato" % D)
if d.count("CHIAVE_DESTINAZIONI") != 3 or "let Some(valore) = fisse.get(CHIAVE_DESTINAZIONI) else {" not in d:
    guai.append("%s: la chiave delle destinazioni si legge fuori da destinazioni_da" % D)
if not re.search(r"pub fn della_sessione\(d: &Destinazioni, porte: &\[u16\]\) -> Vec<SocketAddrV4> \{\s*match d \{\s*Destinazioni::Elenco\(voci\) => voci\s*\.iter\(\)\s*\.filter\(\|v\| porte\.contains\(&v\.port\(\)\)\)\s*\.copied\(\)\s*\.collect\(\),\s*Destinazioni::Assente \| Destinazioni::Malformato => Vec::new\(\),\s*\}\s*\}", d):
    guai.append("%s: della_sessione non da' piu' solo le voci elencate con una porta del lasciapassare" % D)
if not re.search(r"let vietato =\s*ip\.is_loopback\(\) \|\| ip\.octets\(\)\[0\] == 0 \|\| ip\.is_broadcast\(\) \|\| ip\.is_multicast\(\);\s*\(ip\.to_string\(\) == testo && !vietato\)\.then_some\(ip\)", d):
    guai.append("%s: l'indirizzo di una destinazione non e' piu' un IPv4 canonico fuori da 127/8, 0/8, broadcast e multicast" % D)
for radice, _, file in os.walk("src"):
    for f in file:
        p = os.path.join(radice, f)
        if p == D or not f.endswith((".rs", ".dart")):
            continue
        testo = open(p, encoding="utf-8", errors="replace").read()
        if "remotek-agente-destinazioni" in testo or re.search(r"\bCHIAVE_DESTINAZIONI\b", testo):
            guai.append("%s: la chiave delle destinazioni compare fuori da %s" % (p, D))
for radice, _, file in os.walk("flutter/lib"):
    for f in file:
        p = os.path.join(radice, f)
        if f.endswith(".dart") and "remotek-agente-destinazioni" in open(p, encoding="utf-8", errors="replace").read():
            guai.append("%s: la chiave delle destinazioni compare nell'interfaccia" % p)
T = "src/remotek/tunnel.rs"
t = codice(T).split("#[cfg(test)]")[0]
if not re.search(r"pub fn indirizzo_ammesso\(\s*indirizzo: Ipv4Addr,\s*porta: u16,\s*ammesse: &\[u16\],\s*destinazioni: &\[SocketAddrV4\],\s*\) -> Result<SocketAddr, ErroreFlusso> \{\s*if indirizzo != Ipv4Addr::LOCALHOST \{\s*let chiesta = SocketAddrV4::new\(indirizzo, porta\);\s*return if destinazioni\.contains\(&chiesta\) && ammesse\.contains\(&porta\) \{\s*Ok\(SocketAddr::V4\(chiesta\)\)\s*\} else \{\s*Err\(ErroreFlusso::IndirizzoNonAmmesso\)\s*\};\s*\}\s*if porta == 0 \|\| !ammesse\.contains\(&porta\) \{\s*return Err\(ErroreFlusso::PortaNonAmmessa\);\s*\}\s*Ok\(SocketAddr::from\(\(Ipv4Addr::LOCALHOST, porta\)\)\)\s*\}", t):
    guai.append("%s: indirizzo_ammesso ammette un indirizzo diverso da 127.0.0.1 fuori dalle destinazioni della sessione" % T)
if not re.search(r"let Lato::Pc \{\s*porte,\s*destinazioni,\s*\} = &self\.lato\s*else \{", t) or t.count("indirizzo_ammesso(") != 2:
    guai.append("%s: lo stato del PC non passa a indirizzo_ammesso le destinazioni del suo lato" % T)
if not re.search(r"pub fn del_lasciapassare\(valido: Option<&Valido>\) -> Option<TunnelPc> \{\s*del_lasciapassare_con\(valido, &super::destinazioni::destinazioni\(\)\)\s*\}", t) or "destinazioni: della_sessione(d, porte)," not in t:
    guai.append("%s: il tunnel del PC non prende le destinazioni della sessione dalla chiave firmata all'autorizzazione" % T)
if not re.search(r"let \(porte, destinazioni\) = \(tunnel\.porte\.clone\(\), tunnel\.destinazioni\.clone\(\)\);\s*let r = ciclo\(\s*&mut conn,\s*Apertura::Pc \{\s*porte,\s*destinazioni,\s*collega,\s*\},", t):
    guai.append("%s: servi_pc non passa al ciclo le destinazioni del tunnel autorizzato" % T)
if t.count("Apertura::Pc {") != 2:
    guai.append("%s: Apertura::Pc nasce fuori da servi_pc" % T)
if len(re.findall(r"TcpStream::connect\(", t)) != 1 or not re.search(r"pub async fn servi_pc\([\s\S]*hbb_common::timeout\(3000, TcpStream::connect\(indirizzo\)\)[\s\S]*\n\}\n", t):
    guai.append("%s: il PC si collega fuori dall'unico TcpStream::connect di servi_pc" % T)
for f in (T, D):
    for vietato in ("lookup_host", "to_socket_addrs", "ToSocketAddrs", "dns"):
        if vietato in codice(f).split("#[cfg(test)]")[0]:
            guai.append("%s: %s: il tunnel non risolve nomi" % (f, vietato))
if not re.search(r"pub fn descrizione\(v: &Valido\) -> String \{\s*descrizione_con\(v, &super::destinazioni::destinazioni\(\)\)\s*\}", t) or ".chain(della_sessione(d, porte))" not in t:
    guai.append("%s: la voce del CM non mostra le destinazioni della sessione" % T)
S = "src/remotek/scelta_terminale.rs"
if not re.search(r"destinazioni: super::destinazioni::della_sessione\(\s*&super::destinazioni::destinazioni\(\),\s*porte,\s*\),", codice(S)):
    guai.append("%s: la finestra della richiesta non mostra le destinazioni della sessione" % S)
L = "src/remotek/lasciapassare.rs"
if not re.search(r"super::non_presidiato::segnala_porte_malformate\(\);\s*super::destinazioni::segnala_malformate\(&v\);", codice(L)):
    guai.append("%s: verifica_login non segnala la chiave delle destinazioni malformata" % L)
DI = "src/remotek/dichiarazione.rs"
di = codice(DI)
if 'pub const CHIAVE_TUNNEL_DESTINAZIONI: &str = "remotek_tunnel_destinazioni";' not in di or "m.insert(CHIAVE_TUNNEL_DESTINAZIONI.to_owned(), Value::Bool(true));" not in di:
    guai.append("%s: il PC non dichiara remotek_tunnel_destinazioni" % DI)
print("\n".join(guai))
PY
) || esito_destinazioni="${esito_destinazioni:-}"$'\n'"controllo delle destinazioni del tunnel non eseguito: python3 terminato con errore"
if [ -z "$esito_destinazioni" ]; then
  ok "tunnel verso altre macchine solo dalle destinazioni del custom.txt firmato (HARD_SETTINGS, costante su una riga) con una porta del lasciapassare, nessun nome, un solo collegamento del PC (ADR-0037)"
else
  while IFS= read -r r; do
    [ -n "$r" ] && errore "$r"
  done <<<"$esito_destinazioni"
fi

# --- 38. Il custom.txt resta all'aggiornamento dalla finestra ---------------
# Collaudo del remotek-1.4.9-10, osservazione 1: "Aggiorna" della home porta
# alla pagina di installazione e install_me comincia con la disinstallazione
# (rd /s /q della cartella), che cancellava il custom.txt del server non
# presidiato. install_me salva il file prima di {uninstall_str} e lo rimette
# dopo {copy_exe} (src/remotek/reinstallazione.rs). Codice Windows che la CI
# delle MR non compila: se un merge sposta le righe, si vede qui.
esito_reinstallazione=$(python3 - <<'PY'
import re
def codice(f):
    return "\n".join(r.split("//", 1)[0] for r in open(f, encoding="utf-8"))
guai = []
W = "src/platform/windows.rs"
w = codice(W)
m = re.search(r"pub fn install_me\(.*?\n\}\n", w, re.S)
if not m:
    guai.append("%s: install_me non trovata: il custom.txt all'aggiornamento non e' controllato" % W)
else:
    im = m.group(0)
    if not re.search(r"let vecchia_cartella = get_install_info\(\)\.1;", im):
        guai.append("%s: install_me non legge piu' la cartella dell'installazione presente" % W)
    if not re.search(r'"\s*\{salva_custom\}\s*\{uninstall_str\}\s', im):
        guai.append("%s: install_me non salva il custom.txt prima della disinstallazione" % W)
    if not re.search(r"\{copy_exe\}\s*\{rimetti_custom\}\s", im):
        guai.append("%s: install_me non rimette il custom.txt dopo la copia del programma" % W)
    if not re.search(r"salva_custom = crate::remotek::reinstallazione::salva\(&vecchia_cartella\),", im) or not re.search(r"rimetti_custom = crate::remotek::reinstallazione::rimetti\(&vecchia_cartella, &path\),", im):
        guai.append("%s: install_me non usa reinstallazione::salva e rimetti" % W)
print("\n".join(guai))
PY
) || esito_reinstallazione="${esito_reinstallazione:-}"$'\n'"controllo del custom.txt all'aggiornamento non eseguito: python3 terminato con errore"
if [ -z "$esito_reinstallazione" ]; then
  ok "custom.txt salvato prima della disinstallazione di install_me e rimesso dopo la copia (collaudo del -10, oss. 1)"
else
  while IFS= read -r r; do
    [ -n "$r" ] && errore "$r"
  done <<<"$esito_reinstallazione"
fi

# --- 39. Il pannello di sinistra della home scorre -------------------------
# Collaudo del remotek-1.4.9-12, osservazione 1: a 1280x800 il riquadro
# "Installa" del portatile era tagliato e la rotella non scorreva, perche' la
# SingleChildScrollView di buildLeftPane stava in una Column senza Expanded
# (altezza illimitata: non scorre mai). E' cosi' anche upstream: un merge che
# riporta la forma di upstream la toglie senza conflitti, e si vede qui.
esito_pannello=$(python3 - <<'PY'
import re
DHP = "flutter/lib/desktop/pages/desktop_home_page.dart"
testo = "\n".join(r.split("//", 1)[0] for r in open(DHP, encoding="utf-8"))
m = re.search(r"Widget buildLeftPane\(.*?\n  \}\n", testo, re.S)
if not m:
    print("%s: buildLeftPane non trovata: lo scorrimento del pannello non e' controllato" % DHP)
elif not re.search(r"Expanded\(\s*child:\s*SingleChildScrollView\(\s*controller:\s*_leftPaneScrollController", m.group(0)):
    print("%s: in buildLeftPane la SingleChildScrollView non sta piu' in un Expanded: il pannello non scorre e \"Installa\" si taglia sugli schermi bassi" % DHP)
PY
) || esito_pannello="${esito_pannello:-}"$'\n'"controllo dello scorrimento del pannello non eseguito: python3 terminato con errore"
if [ -z "$esito_pannello" ]; then
  ok "pannello di sinistra della home scorrevole: SingleChildScrollView in un Expanded (collaudo del -12, oss. 1)"
else
  while IFS= read -r r; do
    [ -n "$r" ] && errore "$r"
  done <<<"$esito_pannello"
fi

# --- 40. Lo schermo dell'agente: solo col lasciapassare di schermo ---------
# ADR-0039, fase B. Il lasciapassare di schermo si toglie dal login di
# controllo solo se ha la forma di un lasciapassare (la "Password del SO" di un
# tecnico resta); nel controllo normale un lasciapassare che non e' di schermo
# valido rifiuta il login, mai upstream; la durata si conta
# dall'autorizzazione e la chiude il timer; la riga finale esce da on_close;
# il terminale scarta il lasciapassare di schermo. Dalla MR 2: dal
# controllante e dai servizi solo cio' che e' elencato, le opzioni filtrate, i
# permessi spenti che il CM non riaccende, l'input che passa da leggi_blocco e
# le richieste remotek.* col loro ramo, separato da quelli di upstream; dalla
# MR 2 dell'elenco, niente stampa remota verso lo schermo (stampa_ammessa).
esito_schermo=$(python3 - <<'PY'
import re
def codice(f):
    return "\n".join(r.split("//", 1)[0] for r in open(f, encoding="utf-8"))
guai = []
L = "src/remotek/lasciapassare.rs"
l = codice(L).split("#[cfg(test)]")[0]
if not re.search(r"None => true,\s*_ => return None,\s*\};\s*let os = lr\.os_login\.as_mut\(\)\?;\s*if !os\.username\.is_empty\(\) \|\| os\.password\.is_empty\(\) \{\s*return None;\s*\}\s*if controllo && !forma_del_lasciapassare\(&os\.password\) \{\s*return None;\s*\}", l):
    guai.append("%s: togli prende dal login di controllo anche una password senza la forma di un lasciapassare" % L)
if not re.search(r"if tunnel\(valido\.as_ref\(\)\) \|\| schermo\(valido\.as_ref\(\)\) \{", l):
    guai.append("%s: per_il_terminale non scarta piu' il lasciapassare di schermo" % L)
C = "src/server/connection.rs"
c = codice(C)
if not re.search(r"match crate::remotek::schermo::login_controllo\(lasciapassare, \|l\| \{\s*crate::remotek::lasciapassare::verifica_login\(l, &self\.lr\.my_id\)\s*\}\) \{\s*crate::remotek::schermo::LoginControllo::Schermo\(v\) => \{\s*self\.lasciapassare = Some\(v\);\s*\(self\.clipboard, self\.audio, self\.file, self\.restart, self\.recording, self\.block_input, self\.privacy_mode\) =\s*\(false, false, false, false, false, false, false\);\s*\}\s*crate::remotek::schermo::LoginControllo::Rifiuto => \{\s*self\.send_login_error\(crate::remotek::schermo::RIFIUTO_LOGIN\)\.await;\s*sleep\(1\.\)\.await;\s*return false;\s*\}\s*crate::remotek::schermo::LoginControllo::Normale => \{\}\s*\}\s*if !self\.check_privacy_mode_on\(\)\.await \{", c):
    guai.append("%s: il login di controllo non passa da schermo::login_controllo (schermo, rifiuto, upstream)" % C)
if not re.search(r"let con_lasciapassare = lasciapassare\.is_some\(\);\s*if primo_login \{\s*self\.lasciapassare_al_primo_login = con_lasciapassare;\s*\}", c) or not re.search(r"_ => \{\s*if crate::remotek::schermo::rifiuta_login_ripetuto\(primo_login, self\.lasciapassare_al_primo_login, con_lasciapassare\) \{\s*log::warn!\([^;]*\);\s*self\.send_login_error\(crate::remotek::schermo::RIFIUTO_LOGIN\)\.await;\s*sleep\(1\.\)\.await;\s*return false;\s*\}\s*match crate::remotek::schermo::login_controllo", c):
    guai.append("%s: un login di controllo ripetuto con un lasciapassare non si rifiuta (schermo::rifiuta_login_ripetuto)" % C)
if not re.search(r"self\.authorized = true;\s*self\.schermo = crate::remotek::schermo::del_lasciapassare\(self\.lasciapassare\.as_ref\(\)\);", c):
    guai.append("%s: la durata dello schermo non si conta dall'autorizzazione" % C)
if not re.search(r"if conn\.schermo\.as_ref\(\)\.is_some_and\(\|s\| s\.scaduto\(std::time::Instant::now\(\)\)\) \{\s*conn\.send_close_reason_no_retry\(crate::remotek::schermo::MOTIVO_DURATA\)\.await;\s*conn\.on_close\(crate::remotek::schermo::MOTIVO_DURATA, false\)\.await;\s*break;", c):
    guai.append("%s: lo schermo dell'agente non si chiude alla fine della durata" % C)
if not re.search(r"crate::remotek::schermo::registra_fine\(self\.schermo\.as_ref\(\), &self\.lr\.my_id, reason\);", c):
    guai.append("%s: on_close non scrive la riga finale dello schermo dell'agente" % C)
if len(re.findall(r"if !self\.input_dello_schermo\(\)\.await \{\s*return true;\s*\}", c)) != 3:
    guai.append("%s: gli eventi di mouse e tastiera dello schermo non passano da input_dello_schermo nei tre rami" % C)
# ADR-0039, fase B, MR 2: cosa passa e il blocco dell'input.
if not re.search(r"if self\.schermo\.is_some\(\) \{\s*return \(!crate::remotek::schermo::entrata_ammessa\(msg\)\)\.then\(\|\| Self::message_family\(msg\)\);\s*\}\s*Self::authorized_message_scope_violation\(conn_type, msg\)", c):
    guai.append("%s: lo schermo dell'agente non passa da schermo::entrata_ammessa" % C)
if not re.search(r"if conn\.schermo\.is_some\(\) && !crate::remotek::schermo::uscita_ammessa\(&msg\) \{\s*continue;\s*\}\s*match &msg\.union \{\s*Some\(message::Union::Misc\(m\)\) => \{\s*match &m\.union \{\s*Some\(misc::Union::StopService", c):
    guai.append("%s: verso lo schermo dell'agente i servizi non passano da schermo::uscita_ammessa" % C)
if not re.search(r"let option = match self\.schermo \{\s*Some\(_\) => crate::remotek::schermo::opzioni_ammesse\(&option\),\s*None => option,\s*\};", c):
    guai.append("%s: le opzioni del login dello schermo non passano da schermo::opzioni_ammesse" % C)
if not re.search(r"if crate::remotek::schermo::permesso_negato\(crate::remotek::lasciapassare::schermo\(conn\.lasciapassare\.as_ref\(\)\), &name, enabled\) \{", c):
    guai.append("%s: il CM puo' riaccendere i permessi spenti dello schermo dell'agente" % C)
if not re.search(r"let \(passa, annuncio\) = s\.evento\(std::time::Instant::now\(\), eseguibile, crate::remotek::schermo::leggi_blocco\);", c):
    guai.append("%s: l'input dello schermo non guarda schermo::leggi_blocco" % C)
S2 = codice("src/remotek/schermo.rs").split("#[cfg(test)]")[0]
if not re.search(r"#\[cfg\(target_os = \"windows\"\)\]\s*return Ok\(super::blocco::bloccato\(&super::blocco::leggi\(\)\)\);", S2) or "desktop_changed" in S2:
    guai.append("src/remotek/schermo.rs: leggi_blocco su Windows non passa da blocco::leggi e blocco::bloccato (illeggibile = bloccato)")
if len(re.findall(r"Some\(misc::Union::PluginRequest\(p\)\) if crate::remotek::richieste::nostra\(&p\.id\) =>", c)) != 1 or len(re.findall(r"Some\(misc::Union::PluginRequest\(p\)\) if crate::remotek::richieste::nostra\(&p\.id\) =>", codice("src/client/io_loop.rs"))) != 1:
    guai.append("%s: le richieste remotek.* non hanno il loro ramo separato (connection.rs, io_loop.rs)" % C)
# La stampa remota (ramo cfg Windows + flutter, non compilato dalla CI):
# verso lo schermo dell'agente non parte ne' il lavoro ne' l'avviso.
if not re.search(r"ipc::Data::PrinterData\(data\) => \{\s*if !crate::remotek::schermo::stampa_ammessa\(conn\.schermo\.is_some\(\)\) \{\s*log::warn!\([^;]*\);\s*\} else if Self::permission\(keys::OPTION_ENABLE_REMOTE_PRINTER", c) or not re.search(r"pub fn stampa_ammessa\(schermo: bool\) -> bool \{\s*!schermo\s*\}", S2):
    guai.append("%s: la stampa remota (PrinterData) non passa da schermo::stampa_ammessa" % C)
S = "src/remotek/scelta_terminale.rs"
s = codice(S).split("#[cfg(test)]")[0]
m = re.search(r"pub fn testo_schermo\(.*?\n\}\n", s, re.S)
if not m or re.search(r"remotek", m.group(0), re.I):
    guai.append("%s: testo_schermo manca o scrive il marchio a mano (REGOLE 10.3)" % S)
print("\n".join(guai))
PY
) || esito_schermo="${esito_schermo:-}"$'\n'"controllo dello schermo dell'agente non eseguito: python3 terminato con errore"
if [ -z "$esito_schermo" ]; then
  ok "schermo dell'agente solo col lasciapassare di schermo, tolto dal login di controllo solo con la sua forma, rifiuto senza ripiego anche nei login ripetuti, durata dall'autorizzazione e riga finale, elenchi di cio' che passa, input bloccato alla schermata di blocco (ADR-0039, fase B)"
else
  while IFS= read -r r; do
    [ -n "$r" ] && errore "$r"
  done <<<"$esito_schermo"
fi

# --- 41. L'elenco degli elementi: solo allo schermo dell'agente ------------
# ADR-0039, fase B. Il PC risponde a remotek.elementi solo passando da
# elementi::pc::ammessa con lo schermo della connessione (lasciapassare di
# schermo valido), e la risposta arriva dal thread delle letture per il canale
# dei servizi, non dal ciclo; il valore non sta nella cache di UI Automation
# (password: non si chiede); prima di leggere, il blocco di
# src/remotek/blocco.rs (illeggibile = bloccato) e la decisione di
# elementi::bloccato; il PC dichiara remotek_elementi solo su Windows.
esito_elementi=$(python3 - <<'PY'
import re
def codice(f):
    return "\n".join(r.split("//", 1)[0] for r in open(f, encoding="utf-8"))
guai = []
C = "src/server/connection.rs"
c = codice(C)
if len(re.findall(r"Some\(misc::Union::PluginRequest\(p\)\) if p\.id == crate::remotek::elementi::ID => \{\s*if let \(Some\(n\), Some\(tx\)\) = \(crate::remotek::elementi::pc::ammessa\(&p\.content, self\.schermo\.as_mut\(\), &self\.lr\.my_id\), self\.inner\.tx\.clone\(\)\) \{\s*crate::remotek::elementi::pc::leggi\(n, move \|m\| \{", c)) != 1:
    guai.append("%s: remotek.elementi non passa da elementi::pc::ammessa con lo schermo, o non risponde per il canale dei servizi" % C)
P = "src/remotek/elementi/pc.rs"
pc = codice(P).split("#[cfg(test)]")[0]
if not re.search(r"let Some\(s\) = schermo\.filter\(\|s\| !s\.scaduto\(Instant::now\(\)\)\) else \{", pc):
    guai.append("%s: ammessa non vuole lo schermo dell'agente non scaduto" % P)
U = "src/remotek/elementi/uia.rs"
u = codice(U).split("#[cfg(test)]")[0]
cache = re.search(r"const IN_CACHE: \[UIA_PROPERTY_ID; \d+\] = \[(.*?)\];", u, re.S)
if not cache or "UIA_ValueValuePropertyId" in cache.group(1) or "UIA_IsPasswordPropertyId" not in cache.group(1):
    guai.append("%s: il valore e' nella cache di UI Automation, o IsPassword no" % U)
leggi = re.search(r"fn leggi\(&mut self, n: u64, scadenza: Instant\) -> Risposta \{(.*?)\n    \}\n", u, re.S)
corpo = leggi.group(1) if leggi else ""
i_blocco = corpo.find("super::super::blocco::bloccato(&super::super::blocco::leggi())")
i_decide = corpo.find("if bloccato(Some(nome), pc_bloccato, file.as_deref()) {")
i_legge = corpo.find("ElementFromHandleBuildCache")
if min(i_blocco, i_decide, i_legge) < 0 or not (i_blocco < i_decide < i_legge):
    guai.append("%s: la lettura non passa prima da blocco::leggi e elementi::bloccato" % U)
D = "src/remotek/dichiarazione.rs"
d = codice(D).split("#[cfg(test)]")[0]
if not re.search(r"if cfg!\(windows\) \{\s*m\.insert\(CHIAVE_ELEMENTI\.to_owned\(\), Value::Bool\(true\)\);\s*\}", d):
    guai.append("%s: remotek_elementi non e' dichiarato solo su Windows" % D)
print("\n".join(guai))
PY
) || esito_elementi="${esito_elementi:-}"$'\n'"controllo dell'elenco degli elementi non eseguito: python3 terminato con errore"
if [ -z "$esito_elementi" ]; then
  ok "elenco degli elementi solo allo schermo dell'agente, fuori dal ciclo, senza valore in cache, bloccato nel dubbio, dichiarato solo su Windows (ADR-0039, fase B)"
else
  while IFS= read -r r; do
    [ -n "$r" ] && errore "$r"
  done <<<"$esito_elementi"
fi

# --- 42. Metadati macOS -------------------------------------------------------
# PRODUCT_NAME da' il nome a Remotek.app, che src/platform/macos.rs cerca in
# /Applications/<APP_NAME>.app, e al modulo Swift: il customModule di
# MainMenu.xib deve seguirlo, senno' l'app non trova AppDelegate e non parte.
MAC=flutter/macos/Runner
contiene "$MAC/Configs/AppInfo.xcconfig" '^PRODUCT_NAME = Remotek$' 'macOS: PRODUCT_NAME'
contiene "$MAC/Configs/AppInfo.xcconfig" '^PRODUCT_COPYRIGHT = .*Infinitek S\.r\.l\..*RustDesk.*AGPL' \
  'macOS: copyright con attribuzione a RustDesk e licenza'
contiene "$MAC/Info.plist" '<string>remotek</string>' 'macOS: schema URL remotek://'
non_contiene "$MAC/Info.plist" 'rustdesk' 'macOS: nessun nome RustDesk in Info.plist'
non_contiene "$MAC/Base.lproj/MainMenu.xib" 'customModule="RustDesk"' 'macOS: il menu usa il modulo Remotek'
non_contiene flutter/macos/Runner.xcodeproj/project.pbxproj 'PRODUCT_BUNDLE_IDENTIFIER = com\.carriez' \
  'macOS: identificativo it.infinitek.remotek in ogni configurazione'
contiene build.py 'Release/Remotek\.app/Contents/MacOS/' 'build.py: service copiato in Remotek.app'

# --- 43. Android: verso il telefono solo schermo e terminale, dopo il clic -----
# File, terminale e tunnel chiusi nel binario; niente avvio al boot, finestra
# sopra le altre e accesso ai file nel manifest. L'APK finito lo controlla
# .github/scripts/controllo-apk.sh, dopo la fusione col manifest dei plugin.
AND=flutter/android/app/src/main
contiene flutter/android/app/build.gradle 'applicationId "it\.infinitek\.remotek"' 'Android: identificativo'
contiene "$AND/res/values/strings.xml" '<string name="app_name">Remotek</string>' 'Android: nome'
contiene "$AND/AndroidManifest.xml" 'android:scheme="remotek"' 'Android: schema URL remotek://'
contiene "$AND/AndroidManifest.xml" 'android:allowBackup="false"' 'Android: niente copia nel cloud di Google (token)'
non_contiene "$AND/AndroidManifest.xml" 'SYSTEM_ALERT|BOOT_COMPLETED|FloatingWindowService|BootReceiver' \
  'Android: senza avvio al boot e finestra sopra le altre'
if grep 'EXTERNAL_STORAGE' "$AND/AndroidManifest.xml" | grep -qv 'tools:node="remove"'; then
  errore "Android: permesso sui file del telefono dichiarato  [$AND/AndroidManifest.xml]"
else
  ok 'Android: nessun permesso sui file del telefono'
fi
for chiave in FILE_TRANSFER TUNNEL; do
  if grep -A12 'target_os = "android"' src/common.rs | grep -q "keys::OPTION_ENABLE_$chiave,"; then
    ok "Android: $chiave verso il telefono chiuso"
  else
    errore "Android: $chiave verso il telefono  [src/common.rs]"
  fi
done
contiene flutter/lib/mobile/pages/server_page.dart 'child: RemotekVistaTerminale\(connId: client\.id\)' \
  'Android: il cliente vede il terminale in diretta'
if [ "$(grep -c 'remotekScriptMobile(client\.remotek)' flutter/lib/mobile/pages/server_page.dart flutter/lib/models/server_model.dart | grep -c ':1$')" = 2 ]; then
  ok 'Android: lo script di exec si legge prima di accettare'
else
  errore 'Android: lo script di exec prima di accettare  [server_page.dart, server_model.dart]'
fi
contiene "$AND/kotlin/com/carriez/flutter_hbb/MainService.kt" 'registerCallback\(proiezioneFermata' \
  'Android: la condivisione si chiude quando Android ferma la cattura'
contiene "$AND/kotlin/com/carriez/flutter_hbb/MainActivity.kt" '^        sblocco\.onStart\(\)' \
  'Android: sblocco con impronta o PIN'

printf '\nverifica-patch: %s errori, %s avvisi\n' "$errori" "$avvisi"
[ "$errori" -eq 0 ]
