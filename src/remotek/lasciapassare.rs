//! Il PC verifica il lasciapassare dell'agente AI (ADR-0028).
//!
//! remotek-cli lo manda nel login del terminale, in `os_login.password` con
//! `os_login.username` vuoto (src/client.rs, `handle_hash`). Qui si toglie dal
//! login, prima che arrivi altrove, e si verifica come dice il README dell'API
//! ("Lasciapassare dell'agente"): firma Ed25519 della chiave pubblica cablata
//! sui byte del payload, prima di leggere il JSON; poi versione, capacita',
//! modo, PC, finestra di tempo con 30 secondi di tolleranza, nonce mai visto.
//! Il `v` = 1 e' il terminale da amministratore; del `v` = 2 valgono `exec`
//! (ADR-0033), `tunnel` (ADR-0036) e `schermo` (ADR-0039, fase B), da
//! amministratore o da utente: ogni altra capacita' vale come nessun
//! lasciapassare finche' il suo passo non arriva. Il lasciapassare di schermo
//! viaggia nel login di una sessione di controllo normale ([`togli`]). I
//! nonce visti stanno su file (`lasciapassare-visti.json` nella cartella di
//! configurazione del servizio, solo SYSTEM e Administrators su Windows, solo
//! il proprietario altrove) fino a `scade + 30`, cosi' un riavvio del servizio
//! non li dimentica. Un errore del file vale come nonce gia' visto.
//!
//! Un lasciapassare non valido non ferma la connessione: si prosegue come
//! senza (il terminale da utente, col clic del cliente).

use hbb_common::{
    base64::{
        engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
        Engine as _,
    },
    config::Config,
    log,
    message_proto::{login_request, LoginRequest},
    sodiumoxide::crypto::sign,
};
use serde_derive::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    fmt, io,
    path::{Path, PathBuf},
    sync::Mutex,
};

/// La chiave pubblica dell'API, in base64 come `KEY` del `custom.txt`
/// (src/common.rs). Vuota, ogni lasciapassare e' rifiutato.
pub const CHIAVE: &str = "Dv+D4Cwob7srUHd6Is+MZToqnKbrMt5vVFPqHEaB7sg=";

const CONTESTO: &[u8] = b"remotek-lasciapassare-v1.";
/// Secondi di tolleranza per gli orologi, prima di `emesso` e dopo `scade`.
const TOLLERANZA: i64 = 30;

/// Una verifica alla volta sul file dei nonce visti.
static REGISTRO: Mutex<()> = Mutex::new(());

/// Un lasciapassare valido: chi l'ha chiesto, il nonce per l'audit, il modo e
/// la capacita'.
#[derive(Debug, Clone, PartialEq)]
pub struct Valido {
    pub agente: String,
    pub tecnico: String,
    pub nonce: String,
    pub modo: Modo,
    pub capacita: Capacita,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Modo {
    Amministratore,
    /// Gli stessi poteri del terminale da utente: mai l'amministratore.
    Utente,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Capacita {
    /// `v` = 1.
    Terminale,
    /// `v` = 2, `capacita` = `exec`.
    Exec,
    /// `v` = 2, `capacita` = `tunnel` (ADR-0036): le porte del PC (da 1 a 8,
    /// diverse) e la durata in secondi (da 60 a 28800).
    Tunnel { porte: Vec<u16>, durata: u32 },
    /// `v` = 2, `capacita` = `schermo` (ADR-0039, fase B): `porte` = `[]` e
    /// la durata in secondi (da 60 a 28800).
    Schermo { durata: u32 },
}

/// Il lasciapassare chiede l'amministratore: la finestra del caso 2, la
/// scelta del cliente e SYSTEM decidono con questo, mai con `is_some()`.
/// Tunnel e schermo non hanno shell ne' identita' sul PC: mai amministratore.
pub fn amministratore(valido: Option<&Valido>) -> bool {
    valido.is_some_and(|v| {
        v.modo == Modo::Amministratore && matches!(v.capacita, Capacita::Terminale | Capacita::Exec)
    })
}

/// Il lasciapassare della connessione e' di tunnel (ADR-0036).
pub fn tunnel(valido: Option<&Valido>) -> bool {
    valido.is_some_and(|v| matches!(v.capacita, Capacita::Tunnel { .. }))
}

/// Il lasciapassare della connessione e' di schermo (ADR-0039, fase B).
pub fn schermo(valido: Option<&Valido>) -> bool {
    valido.is_some_and(|v| matches!(v.capacita, Capacita::Schermo { .. }))
}

/// Nel login del terminale un lasciapassare di tunnel o di schermo non vale:
/// si prosegue come senza, con una riga di warn.
pub fn per_il_terminale(valido: Option<Valido>, controllante: &str) -> Option<Valido> {
    if tunnel(valido.as_ref()) || schermo(valido.as_ref()) {
        log::warn!(
            "lasciapassare di tunnel o di schermo nel login di un terminale: scartato (controllante {})",
            controllante
        );
        return None;
    }
    valido
}

/// Il lasciapassare della connessione e' di exec: `init_terminal_service`
/// (src/server/connection.rs) apre il servizio del terminale senza
/// pseudo-console, con lo script di src/remotek/exec.rs.
pub fn exec(valido: Option<&Valido>) -> bool {
    valido.is_some_and(|v| v.capacita == Capacita::Exec)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Rifiuto {
    Spenta,
    Formato,
    Firma,
    VersioneOModo,
    /// Un `v` = 2 con una capacita' che il PC non accetta ancora.
    Capacita,
    /// Un `v` = 2 exec con porte o durata, o un tunnel o uno schermo con
    /// porte o durata fuori dalle regole.
    PorteODurata,
    AltroPc,
    NonAncoraValido,
    Scaduto,
    Riusato,
}

impl fmt::Display for Rifiuto {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(match self {
            Rifiuto::Spenta => "funzione spenta",
            Rifiuto::Formato => "formato",
            Rifiuto::Firma => "firma",
            Rifiuto::VersioneOModo => "versione o modo",
            Rifiuto::Capacita => "capacita' non accettata",
            Rifiuto::PorteODurata => "porte o durata",
            Rifiuto::AltroPc => "altro PC",
            Rifiuto::NonAncoraValido => "non ancora valido",
            Rifiuto::Scaduto => "scaduto",
            Rifiuto::Riusato => "riusato",
        })
    }
}

#[derive(Deserialize)]
struct Payload {
    v: i64,
    pc: String,
    agente: String,
    tecnico: String,
    modo: String,
    // Solo nel `v` = 2.
    #[serde(default)]
    capacita: String,
    porte: Option<Vec<u16>>,
    durata: Option<i64>,
    emesso: i64,
    scade: i64,
    nonce: String,
}

/// Toglie il lasciapassare dal login di un terminale, del tunnel (ADR-0036:
/// port forward con host vuoto e porta 0, `tunnel::forma_del_tunnel`) o di
/// una sessione di controllo normale (`union` assente, ADR-0039 fase B):
/// `os_login` con lo username vuoto e la password no. Nel controllo normale
/// la password si toglie solo se ha la [`forma_del_lasciapassare`]: li' puo'
/// essere la "Password del SO" salvata da un tecnico, che resta al suo posto.
/// Il modo con le credenziali di Windows (username non vuoto), il port
/// forward dei tecnici (host e porta veri) e gli altri tipi di connessione
/// restano com'erano.
pub fn togli(lr: &mut LoginRequest) -> Option<String> {
    let controllo = match &lr.union {
        Some(login_request::Union::Terminal(_)) => false,
        Some(login_request::Union::PortForward(pf))
            if super::tunnel::forma_del_tunnel(&pf.host, pf.port) =>
        {
            false
        }
        None => true,
        _ => return None,
    };
    let os = lr.os_login.as_mut()?;
    if !os.username.is_empty() || os.password.is_empty() {
        return None;
    }
    if controllo && !forma_del_lasciapassare(&os.password) {
        return None;
    }
    Some(std::mem::take(&mut os.password))
}

/// La stringa ha la forma di un lasciapassare: payload base64url di un
/// oggetto JSON, un punto, 64 byte di firma in base64url. Non dice se e'
/// valido: lo dice [`verifica`].
pub fn forma_del_lasciapassare(stringa: &str) -> bool {
    let Some((payload, firma)) = stringa.split_once('.') else {
        return false;
    };
    let oggetto = URL_SAFE_NO_PAD
        .decode(payload)
        .is_ok_and(|p| p.first() == Some(&b'{') && p.last() == Some(&b'}'));
    oggetto && URL_SAFE_NO_PAD.decode(firma).is_ok_and(|f| f.len() == 64)
}

/// Il lasciapassare vale solo nel primo login della connessione. Upstream
/// (rustdesk/rustdesk@594e638) lascia ripetere il login con lo stesso ambito,
/// ma il connection manager mostra la finestra del primo `Data::Login`: un
/// lasciapassare arrivato dopo non sarebbe quello che il cliente vede (i nomi
/// dell'agente). Si scarta, con una riga di warn.
pub fn solo_al_primo_login(
    lasciapassare: Option<String>,
    primo_login: bool,
    controllante: &str,
) -> Option<String> {
    if lasciapassare.is_some() && !primo_login {
        log::warn!(
            "lasciapassare in un login ripetuto: scartato (controllante {})",
            controllante
        );
        return None;
    }
    lasciapassare
}

/// Verifica `stringa` per il PC `pc` all'ora `adesso` (secondi unix) con la
/// chiave `chiave` (base64). `visti` sono i nonce gia' accettati, con l'ora
/// fino a cui tenerli.
pub fn verifica(
    stringa: &str,
    chiave: &str,
    pc: &str,
    adesso: i64,
    visti: &mut HashMap<String, i64>,
) -> Result<Valido, Rifiuto> {
    visti.retain(|_, fino| *fino >= adesso);
    let pk = STANDARD
        .decode(chiave)
        .ok()
        .and_then(|k| sign::PublicKey::from_slice(&k))
        .ok_or(Rifiuto::Spenta)?;
    let (payload, firma) = stringa.split_once('.').ok_or(Rifiuto::Formato)?;
    let payload = URL_SAFE_NO_PAD
        .decode(payload)
        .map_err(|_| Rifiuto::Formato)?;
    let firma = URL_SAFE_NO_PAD
        .decode(firma)
        .ok()
        .and_then(|f| sign::Signature::from_bytes(&f).ok())
        .ok_or(Rifiuto::Formato)?;
    // La firma sui byte cosi' come sono arrivati, prima di leggere il JSON.
    let messaggio = [CONTESTO, payload.as_slice()].concat();
    if !sign::verify_detached(&firma, &messaggio, &pk) {
        return Err(Rifiuto::Firma);
    }
    let p: Payload = serde_json::from_slice(&payload).map_err(|_| Rifiuto::Formato)?;
    let (modo, capacita) = modo_e_capacita(&p)?;
    if p.pc != pc {
        return Err(Rifiuto::AltroPc);
    }
    if adesso < p.emesso - TOLLERANZA {
        return Err(Rifiuto::NonAncoraValido);
    }
    if adesso > p.scade + TOLLERANZA {
        return Err(Rifiuto::Scaduto);
    }
    if p.nonce.is_empty() {
        return Err(Rifiuto::Formato);
    }
    if visti.contains_key(&p.nonce) {
        return Err(Rifiuto::Riusato);
    }
    visti.insert(p.nonce.clone(), p.scade + TOLLERANZA);
    Ok(Valido {
        agente: p.agente,
        tecnico: p.tecnico,
        nonce: p.nonce,
        modo,
        capacita,
    })
}

/// `v` = 1: solo `amministratore`, il terminale. `v` = 2, con
/// `amministratore` o `utente`: `exec` con `porte` = `[]` e `durata` = 0;
/// `tunnel` con le porte e la durata di `tunnel::porte_valide` e
/// `tunnel::durata_valida`; `schermo` con `porte` = `[]` e la durata di
/// `tunnel::durata_valida` (0, dell'API prima di remotek-api#163, no).
fn modo_e_capacita(p: &Payload) -> Result<(Modo, Capacita), Rifiuto> {
    let modo = match p.modo.as_str() {
        "amministratore" => Modo::Amministratore,
        "utente" if p.v == 2 => Modo::Utente,
        _ => return Err(Rifiuto::VersioneOModo),
    };
    match p.v {
        1 => Ok((modo, Capacita::Terminale)),
        2 if p.capacita == "tunnel" => match (&p.porte, p.durata) {
            (Some(porte), Some(durata))
                if super::tunnel::porte_valide(porte) && super::tunnel::durata_valida(durata) =>
            {
                Ok((
                    modo,
                    Capacita::Tunnel {
                        porte: porte.clone(),
                        durata: durata as u32,
                    },
                ))
            }
            _ => Err(Rifiuto::PorteODurata),
        },
        2 if p.capacita == "schermo" => match (&p.porte, p.durata) {
            (Some(porte), Some(durata))
                if porte.is_empty() && super::tunnel::durata_valida(durata) =>
            {
                Ok((
                    modo,
                    Capacita::Schermo {
                        durata: durata as u32,
                    },
                ))
            }
            _ => Err(Rifiuto::PorteODurata),
        },
        2 if p.capacita != "exec" => Err(Rifiuto::Capacita),
        2 if !p.porte.as_ref().is_some_and(Vec::is_empty) || p.durata != Some(0) => {
            Err(Rifiuto::PorteODurata)
        }
        2 => Ok((modo, Capacita::Exec)),
        _ => Err(Rifiuto::VersioneOModo),
    }
}

/// Il file dei nonce visti, nella cartella di configurazione del processo
/// (per il servizio Windows, quella di SYSTEM).
fn file_visti() -> PathBuf {
    Config::path("lasciapassare-visti.json")
}

/// I nonce visti scritti in `percorso`, con l'ora fino a cui tenerli. Un file
/// che non c'e' e' un registro vuoto; ogni altro errore torna all'Err.
fn leggi_visti(percorso: &Path) -> io::Result<HashMap<String, i64>> {
    match std::fs::read(percorso) {
        Ok(dati) => {
            serde_json::from_slice(&dati).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(HashMap::new()),
        Err(e) => Err(e),
    }
}

/// Scrive i nonce visti in `percorso`: prima un file accanto, protetto
/// ([`proteggi`]), poi lo sposta al suo posto.
fn scrivi_visti(percorso: &Path, visti: &HashMap<String, i64>) -> io::Result<()> {
    let nuovo = percorso.with_extension("nuovo");
    let dati =
        serde_json::to_vec(visti).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    std::fs::write(&nuovo, dati)?;
    proteggi(&nuovo)?;
    std::fs::rename(&nuovo, percorso)
}

/// Su Windows solo SYSTEM, Administrators e l'utente del processo (il
/// servizio gira come SYSTEM): la stessa DACL protetta del file della memoria
/// condivisa del servizio portatile.
#[cfg(target_os = "windows")]
fn proteggi(percorso: &Path) -> io::Result<()> {
    crate::platform::set_path_permission_for_portable_service_shmem_file(percorso)
        .map_err(|e| io::Error::new(io::ErrorKind::PermissionDenied, e.to_string()))
}

/// Altrove solo il proprietario.
#[cfg(not(target_os = "windows"))]
fn proteggi(percorso: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(percorso, std::fs::Permissions::from_mode(0o600))?;
    }
    #[cfg(not(unix))]
    let _ = percorso;
    Ok(())
}

/// [`verifica`] coi nonce visti scritti in `percorso`. Se il file non si
/// legge o non si scrive, il lasciapassare vale come gia' visto: meglio un
/// agente rifiutato che un lasciapassare usato due volte.
pub fn verifica_con_registro(
    stringa: &str,
    chiave: &str,
    pc: &str,
    adesso: i64,
    percorso: &Path,
) -> Result<Valido, Rifiuto> {
    let mut visti = leggi_visti(percorso).map_err(|e| {
        log::warn!("nonce visti non leggibili ({}): {}", percorso.display(), e);
        Rifiuto::Riusato
    })?;
    let valido = verifica(stringa, chiave, pc, adesso, &mut visti)?;
    scrivi_visti(percorso, &visti).map_err(|e| {
        log::warn!("nonce visti non scrivibili ({}): {}", percorso.display(), e);
        Rifiuto::Riusato
    })?;
    Ok(valido)
}

/// [`verifica_con_registro`] con la chiave cablata, l'ID di questo PC, l'ora e
/// il file dei nonce del servizio. Un rifiuto e' una riga di log con l'ID del
/// controllante, mai la stringa ne' il nonce.
pub fn verifica_login(stringa: &str, controllante: &str) -> Option<Valido> {
    let adesso = hbb_common::get_time() / 1000;
    let esito = match REGISTRO.lock() {
        Ok(_registro) => {
            verifica_con_registro(stringa, CHIAVE, &Config::get_id(), adesso, &file_visti())
        }
        Err(_) => Err(Rifiuto::Riusato),
    };
    match esito {
        Ok(v) => {
            log::info!(
                "lasciapassare valido: agente {}, tecnico {}, {:?} {:?}, controllante {}",
                v.agente,
                v.tecnico,
                v.capacita,
                v.modo,
                controllante
            );
            super::non_presidiato::segnala_elenco_malformato();
            super::non_presidiato::segnala_porte_malformate();
            super::destinazioni::segnala_malformate(&v);
            Some(v)
        }
        Err(e) => {
            log::warn!(
                "lasciapassare rifiutato: {} (controllante {})",
                e,
                controllante
            );
            None
        }
    }
}

/// I due campi facoltativi dell'audit della connessione (README dell'API,
/// "Collegamento alla connessione"): `lasciapassare`, il nonce del
/// lasciapassare valido; per il terminale `amministratore`, se la shell gira
/// con i permessi di amministratore. `sistema`: la shell da amministratore per
/// la scelta del cliente col lasciapassare, SYSTEM sul PC installato e il
/// token del processo sul portatile elevato (src/remotek/scelta_terminale.rs,
/// `come_amministratore`).
pub fn audit(
    audit: &mut Value,
    valido: Option<&Valido>,
    terminale: bool,
    os_username: &str,
    sistema: bool,
) {
    if let Some(v) = valido {
        audit["lasciapassare"] = json!(v.nonce);
    }
    if terminale {
        audit["amministratore"] = json!(sistema || amministratore_os_login(os_username));
    }
}

/// Senza la scelta del cliente, la shell gira da amministratore solo nel modo
/// `os_login` di upstream (nome e password di un amministratore di Windows) su
/// un PC installato: gira come il servizio. Altrimenti la shell da utente non
/// e' mai elevata (src/remotek/token_terminale.rs).
fn amministratore_os_login(os_username: &str) -> bool {
    #[cfg(target_os = "windows")]
    return !os_username.trim().is_empty() && crate::platform::is_installed();
    #[cfg(not(target_os = "windows"))]
    {
        let _ = os_username;
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hbb_common::message_proto::{OSLogin, Terminal};

    // Il vettore del README dell'API (api-v0.8.0, "Lasciapassare dell'agente").
    const CHIAVE_PROVA: &str = "A6EHv/POEL4dcN0Y50vAmWfk1jCbpQ1fHdyGZBJVMbg=";
    const PC: &str = "999000111";
    const EMESSO: i64 = 1791000000;
    const VETTORE: &str = "eyJ2IjoxLCJwYyI6Ijk5OTAwMDExMSIsImFnZW50ZSI6ImFnZW50ZS1tYXJpbyIsInRlY25pY28iOiJtYXJpbyIsIm1vZG8iOiJhbW1pbmlzdHJhdG9yZSIsImVtZXNzbyI6MTc5MTAwMDAwMCwic2NhZGUiOjE3OTEwMDAwNjAsIm5vbmNlIjoiQUFFQ0F3UUZCZ2NJQ1FvTERBME9EdyJ9.BRkkm77ln4n8PxwF7Jmi3_-LiCHX7xGjLFjiXb3Knpc3kg9Rlv6DNoxForK3F28DLaUF5HWkudV4ZaWexK4YDA";

    fn prova(stringa: &str, chiave: &str, pc: &str, adesso: i64) -> Result<Valido, Rifiuto> {
        verifica(stringa, chiave, pc, adesso, &mut HashMap::new())
    }

    /// Un lasciapassare firmato col seme del vettore (0..31) su `payload`.
    fn firmato(payload: &str) -> String {
        let seme: [u8; 32] = std::array::from_fn(|i| i as u8);
        let (_, sk) = sign::keypair_from_seed(&sign::Seed(seme));
        let firma = sign::sign_detached(&[CONTESTO, payload.as_bytes()].concat(), &sk);
        format!(
            "{}.{}",
            URL_SAFE_NO_PAD.encode(payload),
            URL_SAFE_NO_PAD.encode(firma.to_bytes())
        )
    }

    #[test]
    fn vettore_del_readme_valido() {
        assert_eq!(
            prova(VETTORE, CHIAVE_PROVA, PC, EMESSO),
            Ok(Valido {
                agente: "agente-mario".into(),
                tecnico: "mario".into(),
                nonce: "AAECAwQFBgcICQoLDA0ODw".into(),
                modo: Modo::Amministratore,
                capacita: Capacita::Terminale,
            })
        );
        // Lo stesso payload firmato qui da' la stessa stringa.
        let payload = String::from_utf8(
            URL_SAFE_NO_PAD
                .decode(VETTORE.split_once('.').unwrap().0)
                .unwrap(),
        )
        .unwrap();
        assert_eq!(firmato(&payload), VETTORE);
    }

    #[test]
    fn altro_pc_e_finestra_di_tempo() {
        assert_eq!(
            prova(VETTORE, CHIAVE_PROVA, "999000112", EMESSO),
            Err(Rifiuto::AltroPc)
        );
        assert!(prova(VETTORE, CHIAVE_PROVA, PC, EMESSO + 60 + 30).is_ok());
        assert_eq!(
            prova(VETTORE, CHIAVE_PROVA, PC, EMESSO + 60 + 31),
            Err(Rifiuto::Scaduto)
        );
        assert!(prova(VETTORE, CHIAVE_PROVA, PC, EMESSO - 30).is_ok());
        assert_eq!(
            prova(VETTORE, CHIAVE_PROVA, PC, EMESSO - 31),
            Err(Rifiuto::NonAncoraValido)
        );
    }

    #[test]
    fn riusato_finche_non_scade() {
        let mut visti = HashMap::new();
        assert!(verifica(VETTORE, CHIAVE_PROVA, PC, EMESSO, &mut visti).is_ok());
        assert_eq!(
            verifica(VETTORE, CHIAVE_PROVA, PC, EMESSO + 1, &mut visti),
            Err(Rifiuto::Riusato)
        );
        // Dopo scade + 30 il nonce si toglie dalla memoria.
        verifica(VETTORE, CHIAVE_PROVA, PC, EMESSO + 91, &mut visti).unwrap_err();
        assert!(visti.is_empty());
    }

    #[test]
    fn un_byte_alterato_rompe_la_firma() {
        let (payload, firma) = VETTORE.split_once('.').unwrap();
        let altera = |s: &str| {
            let mut b = URL_SAFE_NO_PAD.decode(s).unwrap();
            b[10] ^= 1;
            URL_SAFE_NO_PAD.encode(b)
        };
        for rotto in [
            format!("{payload}.{}", altera(firma)),
            format!("{}.{firma}", altera(payload)),
        ] {
            assert_eq!(prova(&rotto, CHIAVE_PROVA, PC, EMESSO), Err(Rifiuto::Firma));
        }
        // Firmato bene ma con un'altra chiave pubblica: firma.
        assert_eq!(prova(VETTORE, CHIAVE, PC, EMESSO), Err(Rifiuto::Firma));
    }

    #[test]
    fn versione_modo_formato_e_chiave_vuota() {
        let base = r#"{"v":1,"pc":"999000111","agente":"a","tecnico":"t","modo":"amministratore","emesso":1791000000,"scade":1791000060,"nonce":"n"}"#;
        assert!(prova(&firmato(base), CHIAVE_PROVA, PC, EMESSO).is_ok());
        for (da, a) in [
            (r#""v":1"#, r#""v":3"#),
            (r#""modo":"amministratore""#, r#""modo":"utente""#),
        ] {
            let altro = firmato(&base.replace(da, a));
            assert_eq!(
                prova(&altro, CHIAVE_PROVA, PC, EMESSO),
                Err(Rifiuto::VersioneOModo)
            );
        }
        for rotto in [
            firmato("non json"),
            "senza-punto".into(),
            "a.b".into(),
            String::new(),
        ] {
            assert_eq!(
                prova(&rotto, CHIAVE_PROVA, PC, EMESSO),
                Err(Rifiuto::Formato),
                "{rotto}"
            );
        }
        assert_eq!(prova(VETTORE, "", PC, EMESSO), Err(Rifiuto::Spenta));
    }

    // Il vettore v2 del README dell'API (remotek-api 5eec81f): un tunnel.
    const VETTORE_V2: &str = "eyJ2IjoyLCJwYyI6Ijk5OTAwMDExMSIsImFnZW50ZSI6ImFnZW50ZS1tYXJpbyIsInRlY25pY28iOiJtYXJpbyIsIm1vZG8iOiJhbW1pbmlzdHJhdG9yZSIsImNhcGFjaXRhIjoidHVubmVsIiwicG9ydGUiOlsyMiwzMzg5XSwiZHVyYXRhIjozNjAwLCJlbWVzc28iOjE3OTEwMDAwMDAsInNjYWRlIjoxNzkxMDAwMDYwLCJub25jZSI6IkFBRUNBd1FGQmdjSUNRb0xEQTBPRHcifQ.kahITkYNGYmo1y2rCRX08LPvdZjiMCzrQPrcvZExTBF3g_eAAAYyPqPjjgl4pImNa-rcg5LmhkH_yqGFu_hOAw";

    /// Un v2 come quello del README, con capacita', modo, porte e durata dati.
    fn v2(capacita: &str, modo: &str, porte: &str, durata: i64) -> String {
        firmato(&format!(
            r#"{{"v":2,"pc":"999000111","agente":"agente-mario","tecnico":"mario","modo":"{modo}","capacita":"{capacita}","porte":{porte},"durata":{durata},"emesso":1791000000,"scade":1791000060,"nonce":"AAECAwQFBgcICQoLDA0ODw"}}"#
        ))
    }

    #[test]
    fn vettore_v2_del_readme_tunnel_accettato() {
        // Lo stesso payload, firmato qui, da' la stringa del README.
        assert_eq!(
            v2("tunnel", "amministratore", "[22,3389]", 3600),
            VETTORE_V2
        );
        let v = prova(VETTORE_V2, CHIAVE_PROVA, PC, EMESSO).unwrap();
        assert_eq!(
            v.capacita,
            Capacita::Tunnel {
                porte: vec![22, 3389],
                durata: 3600
            }
        );
        // Il tunnel non da' mai l'amministratore, e non e' exec.
        assert!(tunnel(Some(&v)) && !amministratore(Some(&v)) && !exec(Some(&v)));
        assert_eq!(Rifiuto::Capacita.to_string(), "capacita' non accettata");
        // Un byte alterato: la firma si controlla prima della capacita'.
        let rotto = VETTORE_V2.replacen("kahITk", "kahITj", 1);
        assert_eq!(prova(&rotto, CHIAVE_PROVA, PC, EMESSO), Err(Rifiuto::Firma));
    }

    #[test]
    fn v2_exec_accettato_coi_due_modi() {
        for (modo, atteso) in [
            ("amministratore", Modo::Amministratore),
            ("utente", Modo::Utente),
        ] {
            let v = prova(&v2("exec", modo, "[]", 0), CHIAVE_PROVA, PC, EMESSO).unwrap();
            assert_eq!((v.modo, v.capacita), (atteso, Capacita::Exec));
            assert_eq!(v.nonce, "AAECAwQFBgcICQoLDA0ODw");
        }
    }

    #[test]
    fn tunnel_con_porte_e_durata_nei_due_modi() {
        for modo in ["amministratore", "utente"] {
            let v = prova(
                &v2("tunnel", modo, "[1433,8080]", 60),
                CHIAVE_PROVA,
                PC,
                EMESSO,
            )
            .unwrap();
            assert_eq!(
                v.capacita,
                Capacita::Tunnel {
                    porte: vec![1433, 8080],
                    durata: 60
                }
            );
        }
        let otto = "[1,2,3,4,5,6,7,65535]";
        assert!(prova(
            &v2("tunnel", "utente", otto, 28800),
            CHIAVE_PROVA,
            PC,
            EMESSO
        )
        .is_ok());
        for (porte, durata) in [
            ("[]", 3600),
            ("[0]", 3600),
            ("[1433,1433]", 3600),
            ("[1,2,3,4,5,6,7,8,9]", 3600),
            ("[1433]", 59),
            ("[1433]", 28801),
            ("[1433]", 0),
        ] {
            assert_eq!(
                prova(
                    &v2("tunnel", "utente", porte, durata),
                    CHIAVE_PROVA,
                    PC,
                    EMESSO
                ),
                Err(Rifiuto::PorteODurata),
                "{porte} {durata}"
            );
        }
        // Una porta oltre 65535 non si legge nemmeno.
        assert_eq!(
            prova(
                &v2("tunnel", "utente", "[65536]", 3600),
                CHIAVE_PROVA,
                PC,
                EMESSO
            ),
            Err(Rifiuto::Formato)
        );
        // Senza porte o senza durata.
        let senza = firmato(
            r#"{"v":2,"pc":"999000111","agente":"a","tecnico":"t","modo":"utente","capacita":"tunnel","porte":[22],"emesso":1791000000,"scade":1791000060,"nonce":"n"}"#,
        );
        assert_eq!(
            prova(&senza, CHIAVE_PROVA, PC, EMESSO),
            Err(Rifiuto::PorteODurata)
        );
        // Exec con porte resta rifiutato.
        assert_eq!(
            prova(
                &v2("exec", "utente", "[1433]", 3600),
                CHIAVE_PROVA,
                PC,
                EMESSO
            ),
            Err(Rifiuto::PorteODurata)
        );
        // Nel login del terminale il tunnel non vale.
        let t = prova(
            &v2("tunnel", "utente", "[1433]", 60),
            CHIAVE_PROVA,
            PC,
            EMESSO,
        )
        .ok();
        assert_eq!(per_il_terminale(t, "1"), None);
        let e = prova(&v2("exec", "utente", "[]", 0), CHIAVE_PROVA, PC, EMESSO).ok();
        assert_eq!(per_il_terminale(e.clone(), "1"), e);
    }

    #[test]
    fn v2_non_exec_o_con_porte_e_v1_utente_rifiutati() {
        for capacita in ["terminale", "file", ""] {
            assert_eq!(
                prova(
                    &v2(capacita, "amministratore", "[]", 0),
                    CHIAVE_PROVA,
                    PC,
                    EMESSO
                ),
                Err(Rifiuto::Capacita),
                "{capacita}"
            );
        }
        for (porte, durata) in [("[22]", 0), ("[]", 60), ("[22]", 60)] {
            assert_eq!(
                prova(
                    &v2("exec", "utente", porte, durata),
                    CHIAVE_PROVA,
                    PC,
                    EMESSO
                ),
                Err(Rifiuto::PorteODurata)
            );
        }
        // Senza porte e durata, o con un modo che non esiste.
        let senza = firmato(
            r#"{"v":2,"pc":"999000111","agente":"a","tecnico":"t","modo":"utente","capacita":"exec","emesso":1791000000,"scade":1791000060,"nonce":"n"}"#,
        );
        assert_eq!(
            prova(&senza, CHIAVE_PROVA, PC, EMESSO),
            Err(Rifiuto::PorteODurata)
        );
        assert_eq!(
            prova(&v2("exec", "ospite", "[]", 0), CHIAVE_PROVA, PC, EMESSO),
            Err(Rifiuto::VersioneOModo)
        );
        let v1_utente = firmato(
            r#"{"v":1,"pc":"999000111","agente":"a","tecnico":"t","modo":"utente","emesso":1791000000,"scade":1791000060,"nonce":"n"}"#,
        );
        assert_eq!(
            prova(&v1_utente, CHIAVE_PROVA, PC, EMESSO),
            Err(Rifiuto::VersioneOModo)
        );
    }

    #[test]
    fn schermo_con_la_durata_nei_due_modi() {
        for (modo, atteso) in [
            ("amministratore", Modo::Amministratore),
            ("utente", Modo::Utente),
        ] {
            for durata in [60, 3600, 28800] {
                let v =
                    prova(&v2("schermo", modo, "[]", durata), CHIAVE_PROVA, PC, EMESSO).unwrap();
                assert_eq!(
                    (v.modo, &v.capacita),
                    (
                        atteso,
                        &Capacita::Schermo {
                            durata: durata as u32
                        }
                    )
                );
                // Mai amministratore, non tunnel, non exec.
                assert!(schermo(Some(&v)) && !amministratore(Some(&v)));
                assert!(!tunnel(Some(&v)) && !exec(Some(&v)));
            }
        }
        // Durata 0 (l'API prima di remotek-api#163) o fuori limite, porte.
        for (porte, durata) in [
            ("[]", 0),
            ("[]", 59),
            ("[]", 28801),
            ("[]", -60),
            ("[22]", 3600),
        ] {
            assert_eq!(
                prova(
                    &v2("schermo", "utente", porte, durata),
                    CHIAVE_PROVA,
                    PC,
                    EMESSO
                ),
                Err(Rifiuto::PorteODurata),
                "{porte} {durata}"
            );
        }
        // Senza porte o senza durata.
        for payload in [
            r#"{"v":2,"pc":"999000111","agente":"a","tecnico":"t","modo":"utente","capacita":"schermo","durata":600,"emesso":1791000000,"scade":1791000060,"nonce":"n"}"#,
            r#"{"v":2,"pc":"999000111","agente":"a","tecnico":"t","modo":"utente","capacita":"schermo","porte":[],"emesso":1791000000,"scade":1791000060,"nonce":"n"}"#,
        ] {
            assert_eq!(
                prova(&firmato(payload), CHIAVE_PROVA, PC, EMESSO),
                Err(Rifiuto::PorteODurata)
            );
        }
        // Altro PC e tempo come per gli altri.
        let s = v2("schermo", "utente", "[]", 600);
        assert_eq!(
            prova(&s, CHIAVE_PROVA, "999000112", EMESSO),
            Err(Rifiuto::AltroPc)
        );
        assert_eq!(
            prova(&s, CHIAVE_PROVA, PC, EMESSO + 60 + 31),
            Err(Rifiuto::Scaduto)
        );
        // Nel login del terminale lo schermo non vale.
        let v = prova(&s, CHIAVE_PROVA, PC, EMESSO).ok();
        assert!(v.is_some());
        assert_eq!(per_il_terminale(v, "1"), None);
    }

    #[test]
    fn utente_mai_amministratore_ed_exec_senza_elenco_mai_senza_clic() {
        use crate::remotek::{
            non_presidiato::{ammesso_senza_clic, senza_clic, Connessione, Elenco, Porte},
            scelta_terminale,
        };
        let lasciapassare = |modo, capacita| {
            Some(Valido {
                agente: "a".into(),
                tecnico: "t".into(),
                nonce: "n".into(),
                modo,
                capacita,
            })
        };
        let terminale = lasciapassare(Modo::Amministratore, Capacita::Terminale);
        let exec_amm = lasciapassare(Modo::Amministratore, Capacita::Exec);
        let exec_ut = lasciapassare(Modo::Utente, Capacita::Exec);
        // Come in src/server/connection.rs: finestra, scelta, SYSTEM, senza clic
        // (senza l'elenco firmato delle capacita').
        let decisioni = |l: &Option<Valido>| {
            (
                scelta_terminale::richiesta(l.as_ref(), true, scelta_terminale::Pc::Installato)
                    .is_some(),
                scelta_terminale::scelta(
                    amministratore(l.as_ref()),
                    true,
                    scelta_terminale::Pc::Installato,
                    false,
                    "1",
                ),
                scelta_terminale::come_amministratore(
                    amministratore(l.as_ref()),
                    scelta_terminale::Pc::Installato,
                    true,
                ),
                senza_clic(
                    true,
                    ammesso_senza_clic(l.as_ref(), &Elenco::Assente, &Porte::Assente),
                    Connessione::Terminale,
                    true,
                ),
            )
        };
        assert_eq!(decisioni(&terminale), (true, true, true, true));
        assert_eq!(decisioni(&exec_amm), (true, true, true, false));
        assert_eq!(decisioni(&exec_ut), (false, false, false, false));
        assert_eq!(decisioni(&None), (false, false, false, false));
        assert!(exec(exec_ut.as_ref()) && !exec(terminale.as_ref()));
        // L'audit porta il nonce anche del lasciapassare da utente.
        let mut a = json!({"type": 0});
        audit(&mut a, exec_ut.as_ref(), true, "", false);
        assert_eq!(a["lasciapassare"], json!("n"));
    }

    #[test]
    fn campi_dell_audit() {
        let valido = prova(VETTORE, CHIAVE_PROVA, PC, EMESSO).ok();
        let mut a = json!({"type": 0});
        audit(&mut a, valido.as_ref(), true, "", false);
        assert_eq!(
            a,
            json!({"type": 0, "lasciapassare": "AAECAwQFBgcICQoLDA0ODw", "amministratore": false})
        );
        // "Accetta come amministratore": la shell e' SYSTEM.
        let mut a = json!({"type": 0});
        audit(&mut a, valido.as_ref(), true, "", true);
        assert_eq!(a["amministratore"], json!(true));
        let mut a = json!({"type": 0});
        audit(&mut a, None, false, "", false);
        assert_eq!(a, json!({"type": 0}));
    }

    fn login(username: &str, password: &str, terminale: bool) -> LoginRequest {
        let mut lr = LoginRequest {
            os_login: Some(OSLogin {
                username: username.into(),
                password: password.into(),
                ..Default::default()
            })
            .into(),
            ..Default::default()
        };
        if terminale {
            lr.set_terminal(Terminal::new());
        }
        lr
    }

    #[test]
    fn il_login_non_tiene_il_lasciapassare() {
        let mut lr = login("", VETTORE, true);
        assert_eq!(togli(&mut lr).as_deref(), Some(VETTORE));
        assert_eq!(lr.os_login.password, "");
        // Anche dal login del tunnel: port forward con host vuoto e porta 0.
        let mut lr = login("", VETTORE, false);
        lr.set_port_forward(Default::default());
        assert_eq!(togli(&mut lr).as_deref(), Some(VETTORE));
        assert_eq!(lr.os_login.password, "");
        // Il port forward dei tecnici (host e porta veri) tiene la "Password
        // del SO" salvata, anche se ha la forma di un lasciapassare.
        for (host, porta) in [("localhost", 3389), ("RDP", 0), ("", 1433), ("10.0.0.5", 0)] {
            for password in ["pw", VETTORE] {
                let mut lr = login("", password, false);
                lr.set_port_forward(hbb_common::message_proto::PortForward {
                    host: host.into(),
                    port: porta,
                    ..Default::default()
                });
                assert_eq!(togli(&mut lr), None, "{host}:{porta}");
                assert_eq!(lr.os_login.password, password);
                assert_eq!(
                    crate::remotek::tunnel::login_port_forward(None, host, porta, |_| {
                        panic!("verificato")
                    }),
                    crate::remotek::tunnel::LoginPortForward::Upstream
                );
            }
        }
        // Dal login di controllo normale (`union` assente) solo una stringa
        // con la forma di un lasciapassare; la "Password del SO" salvata da
        // un tecnico resta al suo posto.
        let mut lr = login("", VETTORE, false);
        assert_eq!(togli(&mut lr).as_deref(), Some(VETTORE));
        assert_eq!(lr.os_login.password, "");
        for password in [
            "pw",
            "Passw0rd!",
            "a.b",
            "abc.def",
            "eyJ2IjoxfQ.corta",
            &VETTORE.replacen('.', "", 1),
            &format!(
                "{}.{}",
                URL_SAFE_NO_PAD.encode("non json"),
                VETTORE.split_once('.').unwrap().1
            ),
        ] {
            let mut lr = login("", password, false);
            assert_eq!(togli(&mut lr), None, "{password}");
            assert_eq!(lr.os_login.password, password);
            assert!(!forma_del_lasciapassare(password), "{password}");
        }
        // Con lo username (le credenziali di Windows) nemmeno la forma.
        let mut lr = login("Administrator", VETTORE, false);
        assert_eq!(togli(&mut lr), None);
        assert_eq!(lr.os_login.password, VETTORE);
        // File e videocamera restano come sono, anche con la forma.
        for tipo in ["file", "videocamera"] {
            let mut lr = login("", VETTORE, false);
            match tipo {
                "file" => lr.set_file_transfer(Default::default()),
                _ => lr.set_view_camera(Default::default()),
            }
            assert_eq!(togli(&mut lr), None, "{tipo}");
            assert_eq!(lr.os_login.password, VETTORE);
        }
        // Le credenziali di Windows, un login senza password e le altre
        // connessioni restano come sono.
        for (u, p, t) in [
            ("Administrator", "pw", true),
            ("", "", true),
            ("", "pw", false),
        ] {
            let mut lr = login(u, p, t);
            assert_eq!(togli(&mut lr), None);
            assert_eq!(lr.os_login.password, p);
        }
    }

    /// Un percorso nuovo in una cartella temporanea tutta per il test.
    fn registro(nome: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "remotek-lasciapassare-{}-{}",
            nome,
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("lasciapassare-visti.json")
    }

    #[test]
    fn i_nonce_visti_restano_sul_file() {
        let file = registro("file");
        let primo = verifica_con_registro(VETTORE, CHIAVE_PROVA, PC, EMESSO, &file);
        assert!(primo.is_ok(), "{:?}", primo);
        // Come dopo un riavvio: il registro si rilegge dal file.
        assert_eq!(
            verifica_con_registro(VETTORE, CHIAVE_PROVA, PC, EMESSO + 1, &file),
            Err(Rifiuto::Riusato)
        );
        let visti = leggi_visti(&file).unwrap();
        assert_eq!(
            visti.get("AAECAwQFBgcICQoLDA0ODw"),
            Some(&(EMESSO + 60 + TOLLERANZA))
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let modo = std::fs::metadata(&file).unwrap().permissions().mode();
            assert_eq!(modo & 0o777, 0o600);
        }
    }

    #[test]
    fn un_errore_del_registro_vale_come_riusato() {
        // File illeggibile come JSON.
        let rotto = registro("rotto");
        std::fs::write(&rotto, b"non json").unwrap();
        assert_eq!(
            verifica_con_registro(VETTORE, CHIAVE_PROVA, PC, EMESSO, &rotto),
            Err(Rifiuto::Riusato)
        );
        // Al posto del file una cartella: non si legge e non si scrive.
        let cartella = registro("cartella");
        std::fs::create_dir_all(&cartella).unwrap();
        assert_eq!(
            verifica_con_registro(VETTORE, CHIAVE_PROVA, PC, EMESSO, &cartella),
            Err(Rifiuto::Riusato)
        );
        // Cartella del registro che non c'e': non si scrive, quindi rifiutato.
        let senza = registro("senza").with_file_name("manca").join("visti.json");
        assert_eq!(
            verifica_con_registro(VETTORE, CHIAVE_PROVA, PC, EMESSO, &senza),
            Err(Rifiuto::Riusato)
        );
    }

    #[test]
    fn il_lasciapassare_vale_solo_al_primo_login() {
        let l = || Some(VETTORE.to_owned());
        assert_eq!(solo_al_primo_login(l(), true, "1"), l());
        assert_eq!(solo_al_primo_login(l(), false, "1"), None);
        assert_eq!(solo_al_primo_login(None, true, "1"), None);
        assert_eq!(solo_al_primo_login(None, false, "1"), None);
    }
}
