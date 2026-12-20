//! Il lato del pilota di `schermo` (solo Unix): l'elenco `--ammessi`, il
//! socket, il registro e i comandi. Una riga JSON per richiesta, una per
//! risposta, sempre con `"ok"`.

use super::super::terminale::{con_sessione, Evento};
use super::{misure_ridotte, rettangolo_al_vero, scala, Occhi};
use crate::client::{Data, Interface};
use hbb_common::{
    config::{keys::OPTION_ALLOW_AUTO_RECORD_OUTGOING, LocalConfig},
    libc, tokio,
};
use image::{codecs::png::PngEncoder, ImageEncoder, RgbImage};
use serde_derive::Deserialize;
use serde_json::{json, Value};
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{BufRead, BufReader, BufWriter, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, TryLockError};
use std::time::{Duration, Instant};

/// La riga piu' lunga che il pilota puo' mandare.
pub(in crate::remotek::cli) const MASSIMO_RIGA: usize = 64 * 1024;
/// Uscita quando la sessione era su ed e' caduta (il cliente o il PC l'ha
/// chiusa, la rete): il CLI non si ricollega.
pub(in crate::remotek::cli) const USCITA_CADUTA: i32 = 3;
/// Il file JSON lines del registro, nella cartella `--registro`.
const RIGHE_DEL_REGISTRO: &str = "registro.jsonl";

/// L'ID e' in una riga dell'elenco (righe vuote e `#` ignorate).
pub(in crate::remotek::cli) fn ammesso(elenco: &str, id: &str) -> bool {
    elenco
        .lines()
        .map(str::trim)
        .filter(|r| !r.is_empty() && !r.starts_with('#'))
        .any(|r| r == id)
}

fn utente() -> u32 {
    // Non fallisce mai (POSIX).
    unsafe { libc::geteuid() }
}

/// Toglie il socket quando il CLI esce.
struct SocketDaTogliere(PathBuf);

impl Drop for SocketDaTogliere {
    fn drop(&mut self) {
        if let Err(e) = fs::remove_file(&self.0) {
            eprintln!("remotek-cli: socket {} non tolto: {e}", self.0.display());
        }
    }
}

/// Il socket al percorso dato, 0600, in una cartella dell'utente che gli
/// altri non possono scrivere; rifiutato se il percorso esiste.
pub(in crate::remotek::cli) fn crea_socket(percorso: &Path) -> Result<UnixListener, String> {
    let nome = percorso.display();
    if percorso.symlink_metadata().is_ok() {
        return Err(format!("il socket {nome} esiste gia'"));
    }
    let cartella = match percorso.parent() {
        Some(c) if !c.as_os_str().is_empty() => c,
        _ => Path::new("."),
    };
    let m = fs::metadata(cartella).map_err(|e| format!("cartella del socket: {e}"))?;
    if !m.is_dir() || m.uid() != utente() || m.mode() & 0o022 != 0 {
        return Err(format!(
            "la cartella del socket {nome} non e' dell'utente o e' scrivibile da altri"
        ));
    }
    // Il socket nasce gia' 0600: nessuno spiraglio prima di `set_permissions`.
    let prima = unsafe { libc::umask(0o177) };
    let ascolto = UnixListener::bind(percorso);
    unsafe { libc::umask(prima) };
    let ascolto = ascolto.map_err(|e| format!("socket {nome}: {e}"))?;
    if let Err(e) = fs::set_permissions(percorso, fs::Permissions::from_mode(0o600)) {
        fs::remove_file(percorso).ok();
        return Err(format!("socket {nome}: {e}"));
    }
    Ok(ascolto)
}

/// Le immagini consegnate e una riga JSON per comando e per azione.
pub(in crate::remotek::cli) struct Registro {
    cartella: PathBuf,
    righe: File,
    consegne: u64,
}

impl Registro {
    /// La cartella si crea 0700; se c'e' dev'essere dell'utente e chiusa agli
    /// altri (nessun permesso per gruppo e altri).
    pub(in crate::remotek::cli) fn apri(cartella: &Path) -> Result<Self, String> {
        let nome = cartella.display();
        match fs::symlink_metadata(cartella) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => DirBuilder::new()
                .mode(0o700)
                .create(cartella)
                .map_err(|e| format!("registro {nome}: {e}"))?,
            Err(e) => return Err(format!("registro {nome}: {e}")),
            Ok(m) if !m.is_dir() || m.uid() != utente() || m.mode() & 0o077 != 0 => {
                return Err(format!(
                    "il registro {nome} non e' una cartella dell'utente chiusa agli altri (0700)"
                ))
            }
            Ok(_) => {}
        }
        let cartella = fs::canonicalize(cartella).map_err(|e| format!("registro {nome}: {e}"))?;
        let righe = OpenOptions::new()
            .append(true)
            .create(true)
            .mode(0o600)
            .open(cartella.join(RIGHE_DEL_REGISTRO))
            .map_err(|e| format!("registro {nome}: {e}"))?;
        Ok(Self {
            cartella,
            righe,
            consegne: 0,
        })
    }

    /// Una riga con l'ora UTC.
    pub(in crate::remotek::cli) fn scrivi(&mut self, mut riga: Value) -> Result<(), String> {
        let ora = hbb_common::chrono::Utc::now()
            .to_rfc3339_opts(hbb_common::chrono::SecondsFormat::Millis, true);
        if let Some(campi) = riga.as_object_mut() {
            campi.insert("ora".to_owned(), ora.into());
        }
        writeln!(self.righe, "{riga}").map_err(|e| format!("registro: {e}"))
    }

    /// L'immagine in un file nuovo (PNG, 0600).
    fn salva(&mut self, img: &RgbImage, numero: u64, tipo: &str) -> Result<PathBuf, String> {
        self.consegne += 1;
        let file = self
            .cartella
            .join(format!("{:06}-f{numero}-{tipo}.png", self.consegne));
        let scritto = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&file)
            .map_err(|e| e.to_string())
            .and_then(|f| {
                let mut w = BufWriter::new(f);
                PngEncoder::new(&mut w)
                    .write_image(img, img.width(), img.height(), image::ColorType::Rgb8)
                    .map_err(|e| e.to_string())?;
                w.flush().map_err(|e| e.to_string())
            });
        scritto.map_err(|e| format!("immagine {}: {e}", file.display()))?;
        Ok(file)
    }
}

/// Una riga letta dal pilota.
#[derive(Debug, PartialEq)]
pub(in crate::remotek::cli) enum Riga {
    Testo(String),
    TroppoLunga,
    NonUtf8,
}

/// La riga successiva fino a `\n`, al massimo `massimo` byte (il resto di una
/// riga troppo lunga si legge e si butta). `None` alla fine.
pub(in crate::remotek::cli) fn leggi_riga(
    r: &mut impl BufRead,
    massimo: usize,
) -> std::io::Result<Option<Riga>> {
    let (mut riga, mut troppo, mut letto) = (Vec::new(), false, false);
    loop {
        let buf = match r.fill_buf() {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        if buf.is_empty() {
            if !letto {
                return Ok(None);
            }
            break;
        }
        letto = true;
        let fine = buf.iter().position(|b| *b == b'\n');
        let pezzo = &buf[..fine.unwrap_or(buf.len())];
        if riga.len() + pezzo.len() > massimo {
            troppo = true;
            riga.clear();
        } else if !troppo {
            riga.extend_from_slice(pezzo);
        }
        let usati = fine.map_or(buf.len(), |i| i + 1);
        r.consume(usati);
        if fine.is_some() {
            break;
        }
    }
    if troppo {
        return Ok(Some(Riga::TroppoLunga));
    }
    if riga.last() == Some(&b'\r') {
        riga.pop();
    }
    Ok(Some(
        String::from_utf8(riga).map_or(Riga::NonUtf8, Riga::Testo),
    ))
}

#[derive(Debug, PartialEq, Deserialize)]
#[serde(tag = "cmd", rename_all = "lowercase")]
pub(in crate::remotek::cli) enum Richiesta {
    Stato,
    Osserva,
    Zoom {
        fotogramma: u64,
        x: f64,
        y: f64,
        w: f64,
        h: f64,
    },
    Chiudi,
}

impl Richiesta {
    fn nome(&self) -> &'static str {
        match self {
            Richiesta::Stato => "stato",
            Richiesta::Osserva => "osserva",
            Richiesta::Zoom { .. } => "zoom",
            Richiesta::Chiudi => "chiudi",
        }
    }
}

/// Un errore per il pilota: un codice breve e un testo.
#[derive(Debug, PartialEq)]
pub(in crate::remotek::cli) struct Errore {
    pub(in crate::remotek::cli) codice: &'static str,
    testo: String,
}

fn errore(codice: &'static str, testo: impl Into<String>) -> Errore {
    Errore {
        codice,
        testo: testo.into(),
    }
}

/// Quello che il pilota usa: i fotogrammi, il registro, la fine.
pub(in crate::remotek::cli) struct Pilota {
    pub(in crate::remotek::cli) occhi: Arc<Occhi>,
    pub(in crate::remotek::cli) registro: Registro,
    pub(in crate::remotek::cli) fine: Sender<Evento>,
}

impl Pilota {
    /// La risposta a una riga, registrata; `true` se il pilota chiude.
    pub(in crate::remotek::cli) fn rispondi(&mut self, riga: Riga) -> (Value, bool) {
        let richiesta = match riga {
            Riga::TroppoLunga => Err(errore(
                "riga_troppo_lunga",
                format!("riga oltre {MASSIMO_RIGA} byte"),
            )),
            Riga::NonUtf8 => Err(errore("json_non_valido", "riga non UTF-8")),
            Riga::Testo(t) => serde_json::from_str::<Value>(&t)
                .map_err(|e| errore("json_non_valido", e.to_string()))
                .and_then(|v| {
                    serde_json::from_value::<Richiesta>(v)
                        .map_err(|e| errore("comando_non_valido", e.to_string()))
                }),
        };
        let chiudi = richiesta == Ok(Richiesta::Chiudi);
        let (comando, numero, esito) = match richiesta {
            Ok(r) => {
                let nome = r.nome();
                let esito = self.esegui(r);
                let numero = esito
                    .as_ref()
                    .ok()
                    .and_then(|v| v.get("fotogramma").cloned());
                (Some(nome), numero, esito)
            }
            Err(e) => (None, None, Err(e)),
        };
        let riga = json!({
            "comando": comando,
            "fotogramma": numero,
            "esito": esito.as_ref().map_or_else(|e| e.codice, |_| "ok"),
        });
        let esito = self
            .registro
            .scrivi(riga)
            .map_err(|e| errore("registro", e))
            .and(esito);
        let risposta = match esito {
            Ok(mut v) => {
                v["ok"] = true.into();
                v
            }
            Err(e) => json!({"ok": false, "errore": {"codice": e.codice, "testo": e.testo}}),
        };
        (risposta, chiudi)
    }

    fn esegui(&mut self, richiesta: Richiesta) -> Result<Value, Errore> {
        match richiesta {
            Richiesta::Stato => {
                let v = self.occhi.vista();
                let monitor: Vec<Value> = v
                    .monitor
                    .iter()
                    .enumerate()
                    .map(|(i, m)| json!({"indice": i, "x": m.x, "y": m.y, "larghezza": m.w, "altezza": m.h}))
                    .collect();
                Ok(json!({
                    "collegato": v.collegato,
                    "connessione": v.diretta.map(|d| if d { "diretta" } else { "relay" }),
                    "monitor": monitor,
                    "ultimo_fotogramma": v.numero,
                    "pausa": false,
                }))
            }
            Richiesta::Osserva => {
                let f = self.occhi.consegna().ok_or_else(|| {
                    errore("nessun_fotogramma", "nessun fotogramma arrivato dal PC")
                })?;
                let img = f.ridotto();
                let file = self
                    .registro
                    .salva(&img, f.numero, "osserva")
                    .map_err(|e| errore("registro", e))?;
                Ok(json!({
                    "file": file,
                    "fotogramma": f.numero,
                    "arrivo": f.ora_di_arrivo(),
                    "monitor": f.monitor,
                    "larghezza": f.w,
                    "altezza": f.h,
                    "larghezza_ridotta": img.width(),
                    "altezza_ridotta": img.height(),
                    "scala": scala(f.w as u32, f.h as u32),
                }))
            }
            Richiesta::Zoom {
                fotogramma,
                x,
                y,
                w,
                h,
            } => {
                let f = self.occhi.tenuto(fotogramma).ok_or_else(|| {
                    errore(
                        "fotogramma_vecchio",
                        format!("fotogramma {fotogramma} non piu' tenuto"),
                    )
                })?;
                let vere = (f.w as u32, f.h as u32);
                let r = rettangolo_al_vero((x, y, w, h), misure_ridotte(vere.0, vere.1), vere)
                    .ok_or_else(|| {
                        errore("fuori_immagine", "rettangolo vuoto o fuori dall'immagine")
                    })?;
                let file = self
                    .registro
                    .salva(&f.ritaglio(r), fotogramma, "zoom")
                    .map_err(|e| errore("registro", e))?;
                Ok(json!({
                    "file": file,
                    "fotogramma": fotogramma,
                    "x": r.x,
                    "y": r.y,
                    "larghezza": r.w,
                    "altezza": r.h,
                }))
            }
            Richiesta::Chiudi => Ok(json!({})),
        }
    }
}

/// Un pilota alla volta: chi si collega mentre un altro e' servito riceve
/// l'errore `occupato`.
fn ascolta(ascolto: UnixListener, pilota: Arc<Mutex<Pilota>>) {
    std::thread::spawn(move || {
        for flusso in ascolto.incoming() {
            let flusso = match flusso {
                Ok(f) => f,
                Err(e) => {
                    eprintln!("remotek-cli: socket: {e}");
                    continue;
                }
            };
            let pilota = pilota.clone();
            std::thread::spawn(move || match pilota.try_lock() {
                Ok(mut p) => servi(flusso, &mut p),
                Err(TryLockError::Poisoned(p)) => servi(flusso, &mut p.into_inner()),
                Err(TryLockError::WouldBlock) => {
                    let risposta = json!({"ok": false, "errore": {"codice": "occupato", "testo": "c'e' gia' un pilota collegato"}});
                    // Il secondo pilota se n'e' gia' andato: niente da fare.
                    writeln!(&flusso, "{risposta}").ok();
                }
            });
        }
    });
}

fn servi(flusso: UnixStream, pilota: &mut Pilota) {
    let mut scrittore = match flusso.try_clone() {
        Ok(s) => s,
        Err(e) => return eprintln!("remotek-cli: socket: {e}"),
    };
    let mut lettore = BufReader::new(flusso);
    loop {
        let riga = match leggi_riga(&mut lettore, MASSIMO_RIGA) {
            Ok(Some(r)) => r,
            Ok(None) => return,
            Err(e) => return eprintln!("remotek-cli: socket: {e}"),
        };
        let (risposta, chiudi) = pilota.rispondi(riga);
        if let Err(e) = writeln!(scrittore, "{risposta}") {
            return eprintln!("remotek-cli: socket: {e}");
        }
        if chiudi {
            // Fallisce solo se il CLI sta gia' uscendo.
            pilota.fine.send(Evento::FineInput).ok();
            return;
        }
    }
}

/// SIGINT e SIGTERM chiudono come `chiudi`.
fn ai_segnali(fine: Sender<Evento>) {
    std::thread::spawn(move || {
        let esito = super::super::nel_runtime(async {
            let mut termina =
                tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
                    .map_err(|e| format!("segnali: {e}"))?;
            tokio::select! {
                r = tokio::signal::ctrl_c() => r.map_err(|e| format!("segnali: {e}")),
                _ = termina.recv() => Ok(()),
            }
        });
        match esito {
            // Fallisce solo se il CLI sta gia' uscendo.
            Ok(()) => drop(fine.send(Evento::FineInput)),
            Err(e) => eprintln!("remotek-cli: {e}"),
        }
    });
}

/// Gli eventi della sessione fino alla fine: 0 se chiude il pilota (o un
/// segnale), `USCITA_CADUTA` se la sessione cade dopo il collegamento, un
/// errore (uscita 1) se non si collega entro `attesa`.
pub(in crate::remotek::cli) fn attendi(
    occhi: &Occhi,
    eventi: &Receiver<Evento>,
    attesa: Duration,
    rifiuta_non_cifrata: impl Fn(),
) -> Result<i32, String> {
    let mut scadenza = Some(Instant::now() + attesa);
    let mut avvisato = false;
    loop {
        let evento = match scadenza {
            Some(s) => match eventi.recv_timeout(s.saturating_duration_since(Instant::now())) {
                Ok(e) => e,
                Err(RecvTimeoutError::Timeout) => {
                    return Err(format!(
                        "nessuna risposta entro {} secondi",
                        attesa.as_secs()
                    ))
                }
                Err(RecvTimeoutError::Disconnected) => return Err("sessione chiusa".to_owned()),
            },
            None => eventi
                .recv()
                .unwrap_or_else(|_| Evento::Errore("sessione chiusa".to_owned())),
        };
        match evento {
            Evento::Attesa if !avvisato => {
                eprintln!("remotek-cli: in attesa che il cliente accetti");
                avvisato = true;
            }
            Evento::NonCifrata => {
                rifiuta_non_cifrata();
                return Err("connessione non cifrata da un capo all'altro: rifiutata".to_owned());
            }
            Evento::Connesso(_) if scadenza.is_some() => {
                occhi.vista().collegato = true;
                scadenza = None;
                eprintln!("remotek-cli: collegato");
            }
            Evento::Errore(e) if scadenza.is_none() => {
                occhi.vista().collegato = false;
                eprintln!("remotek-cli: sessione caduta: {e}");
                return Ok(USCITA_CADUTA);
            }
            Evento::Errore(e) => return Err(e),
            Evento::FineInput => return Ok(0),
            _ => {}
        }
    }
}

/// `schermo <ID>`: prima l'elenco, il registro e il socket (uscita 2), poi
/// l'accesso dell'account (`verifica`, uscita 1), poi la sessione.
pub(in crate::remotek::cli) fn schermo(
    id: &str,
    socket: &Path,
    registro: &Path,
    ammessi: &Path,
    relay: bool,
    attesa: u64,
    verifica: impl FnOnce() -> Result<(), String>,
) -> i32 {
    let uso = |e: String| {
        eprintln!("remotek-cli: {e}");
        super::super::USCITA_USO
    };
    match fs::read_to_string(ammessi) {
        Ok(elenco) if ammesso(&elenco, id) => {}
        Ok(_) => return uso(format!("il PC {id} non e' nell'elenco --ammessi")),
        Err(e) => return uso(format!("elenco --ammessi {}: {e}", ammessi.display())),
    }
    if LocalConfig::get_bool_option(OPTION_ALLOW_AUTO_RECORD_OUTGOING) {
        return uso(
            "la registrazione automatica delle sessioni e' accesa: il CLI non registra".to_owned(),
        );
    }
    let registro = match Registro::apri(registro) {
        Ok(r) => r,
        Err(e) => return uso(e),
    };
    let ascolto = match crea_socket(socket) {
        Ok(a) => a,
        Err(e) => return uso(e),
    };
    let _togli = SocketDaTogliere(socket.to_owned());
    let occhi = Arc::new(Occhi::default());
    let esito = verifica().and_then(|()| {
        con_sessione(
            id,
            false,
            false,
            relay,
            Some(occhi.clone()),
            None::<fn() -> Result<String, String>>,
            |session, eventi, fine| {
                let pilota = Pilota {
                    occhi: occhi.clone(),
                    registro,
                    fine: fine.clone(),
                };
                ascolta(ascolto, Arc::new(Mutex::new(pilota)));
                ai_segnali(fine);
                attendi(&occhi, eventi, Duration::from_secs(attesa), || {
                    session.send(Data::RejectInsecureConnection)
                })
            },
        )
    });
    esito.unwrap_or_else(|e| {
        eprintln!("remotek-cli: {e}");
        super::super::USCITA_ERRORE
    })
}

#[cfg(test)]
mod tests {
    use super::super::tests::immagine;
    use super::*;
    use std::io::Read;

    /// Una cartella nuova 0700 (la cartella temporanea e' scrivibile da tutti).
    pub(in crate::remotek::cli) fn cartella(nome: &str) -> PathBuf {
        let c = std::env::temp_dir().join(format!("remotek-schermo-{}-{nome}", std::process::id()));
        fs::remove_dir_all(&c).ok();
        DirBuilder::new().mode(0o700).create(&c).unwrap();
        c
    }

    fn modo(p: &Path) -> u32 {
        fs::symlink_metadata(p).unwrap().mode() & 0o777
    }

    #[test]
    fn l_elenco_degli_ammessi() {
        let elenco = "# VM di prova\n\n  123456789  \n987654321\n#111222333\n";
        assert!(ammesso(elenco, "123456789"));
        assert!(ammesso(elenco, "987654321"));
        assert!(!ammesso(elenco, "111222333"));
        assert!(!ammesso(elenco, "12345678"));
        assert!(!ammesso(elenco, ""));
        assert!(!ammesso("", "123456789"));
    }

    #[test]
    fn il_socket_e_0600_e_mai_su_un_percorso_che_esiste() {
        let c = cartella("socket");
        let p = c.join("pilota.sock");
        let ascolto = crea_socket(&p).unwrap();
        assert_eq!(modo(&p), 0o600);
        assert!(crea_socket(&p).unwrap_err().contains("esiste"));
        drop(ascolto);
        drop(SocketDaTogliere(p.clone()));
        assert!(p.symlink_metadata().is_err());
        fs::write(&p, "").unwrap();
        assert!(crea_socket(&p).is_err());
        // Una cartella scrivibile da altri no.
        let aperta = c.join("aperta");
        fs::create_dir(&aperta).unwrap();
        fs::set_permissions(&aperta, fs::Permissions::from_mode(0o777)).unwrap();
        assert!(crea_socket(&aperta.join("s"))
            .unwrap_err()
            .contains("scrivibile"));
        fs::remove_dir_all(&c).unwrap();
    }

    #[test]
    fn la_cartella_del_registro() {
        let c = cartella("registro");
        let r = c.join("nuovo");
        let mut registro = Registro::apri(&r).unwrap();
        assert_eq!(modo(&r), 0o700);
        assert_eq!(modo(&r.join(RIGHE_DEL_REGISTRO)), 0o600);
        registro.scrivi(json!({"comando": "stato"})).unwrap();
        let riga = fs::read_to_string(r.join(RIGHE_DEL_REGISTRO)).unwrap();
        let v: Value = serde_json::from_str(riga.trim()).unwrap();
        assert_eq!(v["comando"], "stato");
        assert!(v["ora"].as_str().unwrap().ends_with('Z'));
        // Riaperta, si aggiunge.
        assert!(Registro::apri(&r).is_ok());
        fs::set_permissions(&r, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(Registro::apri(&r).is_err());
        fs::write(c.join("file"), "").unwrap();
        assert!(Registro::apri(&c.join("file")).is_err());
        fs::remove_dir_all(&c).unwrap();
    }

    #[test]
    fn righe_lunghe_e_finali() {
        let mut testo = format!("a\r\n{}\nb\n", "x".repeat(20)).into_bytes();
        testo.extend_from_slice(b"\xffc");
        let mut dati = std::io::Cursor::new(testo);
        let mut r = BufReader::with_capacity(4, &mut dati);
        assert_eq!(
            leggi_riga(&mut r, 10).unwrap(),
            Some(Riga::Testo("a".into()))
        );
        assert_eq!(leggi_riga(&mut r, 10).unwrap(), Some(Riga::TroppoLunga));
        assert_eq!(
            leggi_riga(&mut r, 10).unwrap(),
            Some(Riga::Testo("b".into()))
        );
        assert_eq!(leggi_riga(&mut r, 10).unwrap(), Some(Riga::NonUtf8));
        assert_eq!(leggi_riga(&mut r, 10).unwrap(), None);
    }

    pub(in crate::remotek::cli) fn pilota(nome: &str) -> (Pilota, Receiver<Evento>, PathBuf) {
        let c = cartella(nome);
        let (fine, eventi) = std::sync::mpsc::channel();
        let pilota = Pilota {
            occhi: Arc::new(Occhi::default()),
            registro: Registro::apri(&c).unwrap(),
            fine,
        };
        (pilota, eventi, c)
    }

    pub(in crate::remotek::cli) fn chiedi(p: &mut Pilota, riga: &str) -> Value {
        p.rispondi(Riga::Testo(riga.to_owned())).0
    }

    #[test]
    fn dal_socket_errori_senza_perdere_il_pilota() {
        let (mut p, eventi, c) = pilota("socket-righe");
        let (mut noi, loro) = UnixStream::pair().unwrap();
        let servito = std::thread::spawn(move || servi(loro, &mut p));
        let lunga = format!(
            "{{\"cmd\":\"stato\",\"x\":\"{}\"}}",
            "x".repeat(MASSIMO_RIGA)
        );
        for riga in [
            "non json",
            &lunga,
            "{\"cmd\":\"vola\"}",
            "[1]",
            "{\"cmd\":\"stato\"}",
            "{\"cmd\":\"chiudi\"}",
        ] {
            writeln!(noi, "{riga}").unwrap();
        }
        let mut risposte = String::new();
        noi.read_to_string(&mut risposte).unwrap();
        servito.join().unwrap();
        let risposte: Vec<Value> = risposte
            .lines()
            .map(|r| serde_json::from_str(r).unwrap())
            .collect();
        let codici: Vec<&Value> = risposte.iter().map(|r| &r["errore"]["codice"]).collect();
        assert_eq!(
            codici[..4],
            [
                "json_non_valido",
                "riga_troppo_lunga",
                "comando_non_valido",
                "comando_non_valido"
            ]
        );
        assert_eq!(risposte[4]["ok"], true);
        assert_eq!(risposte[4]["collegato"], false);
        assert_eq!(risposte[4]["ultimo_fotogramma"], 0);
        assert_eq!(risposte[5]["ok"], true);
        assert!(matches!(eventi.try_recv(), Ok(Evento::FineInput)));
        let righe = fs::read_to_string(c.join(RIGHE_DEL_REGISTRO)).unwrap();
        assert_eq!(righe.lines().count(), 6);
        fs::remove_dir_all(&c).unwrap();
    }

    #[test]
    fn osserva_e_zoom() {
        let (mut p, _eventi, c) = pilota("osserva");
        let r = chiedi(&mut p, r#"{"cmd":"osserva"}"#);
        assert_eq!(r["errore"]["codice"], "nessun_fotogramma");
        p.occhi.arrivato(0, &immagine(1920, 1080, 64));
        let r = chiedi(&mut p, r#"{"cmd":"osserva"}"#);
        assert_eq!(r["ok"], true, "{r}");
        assert_eq!(
            (r["fotogramma"].as_u64(), r["larghezza"].as_u64()),
            (Some(1), Some(1920))
        );
        assert_eq!(
            (
                r["larghezza_ridotta"].as_u64(),
                r["altezza_ridotta"].as_u64()
            ),
            (Some(1280), Some(720))
        );
        let file = PathBuf::from(r["file"].as_str().unwrap());
        assert!(file.starts_with(fs::canonicalize(&c).unwrap()));
        assert_eq!(modo(&file), 0o600);
        assert_eq!(
            image::open(&file).unwrap().to_rgb8().dimensions(),
            (1280, 720)
        );
        // Lo stesso fotogramma due volte: due file.
        let r2 = chiedi(&mut p, r#"{"cmd":"osserva"}"#);
        assert_ne!(r2["file"], r["file"]);
        let z = chiedi(
            &mut p,
            r#"{"cmd":"zoom","fotogramma":1,"x":100,"y":50,"w":20,"h":10}"#,
        );
        assert_eq!(
            (
                z["x"].as_u64(),
                z["y"].as_u64(),
                z["larghezza"].as_u64(),
                z["altezza"].as_u64()
            ),
            (Some(150), Some(75), Some(30), Some(15))
        );
        let zoom = image::open(z["file"].as_str().unwrap()).unwrap().to_rgb8();
        assert_eq!(zoom.get_pixel(0, 0).0, [150, 75, (150 + 75) as u8]);
        let fuori = chiedi(
            &mut p,
            r#"{"cmd":"zoom","fotogramma":1,"x":1270,"y":0,"w":20,"h":10}"#,
        );
        assert_eq!(fuori["errore"]["codice"], "fuori_immagine");
        let vecchio = chiedi(
            &mut p,
            r#"{"cmd":"zoom","fotogramma":7,"x":0,"y":0,"w":1,"h":1}"#,
        );
        assert_eq!(vecchio["errore"]["codice"], "fotogramma_vecchio");
        let righe = fs::read_to_string(c.join(RIGHE_DEL_REGISTRO)).unwrap();
        let righe: Vec<Value> = righe
            .lines()
            .map(|r| serde_json::from_str(r).unwrap())
            .collect();
        assert_eq!(
            (&righe[0]["comando"], &righe[0]["esito"]),
            (&json!("osserva"), &json!("nessun_fotogramma"))
        );
        assert_eq!(
            (&righe[1]["fotogramma"], &righe[1]["esito"]),
            (&json!(1), &json!("ok"))
        );
        assert_eq!(righe[4]["esito"], "fuori_immagine");
        fs::remove_dir_all(&c).unwrap();
    }

    #[test]
    fn la_fine_della_sessione() {
        let occhi = Occhi::default();
        let codice = |eventi: Vec<Evento>| {
            let (tx, rx) = std::sync::mpsc::channel();
            for e in eventi {
                tx.send(e).unwrap();
            }
            drop(tx);
            attendi(&occhi, &rx, Duration::from_secs(5), || {})
        };
        assert_eq!(
            codice(vec![
                Evento::Attesa,
                Evento::Connesso(true),
                Evento::FineInput
            ]),
            Ok(0)
        );
        assert_eq!(
            codice(vec![
                Evento::Connesso(true),
                Evento::Errore("chiusa".into())
            ]),
            Ok(USCITA_CADUTA)
        );
        assert!(!occhi.vista().collegato);
        assert_eq!(
            codice(vec![Evento::Errore("rifiutato".into())]),
            Err("rifiutato".into())
        );
        assert!(codice(vec![Evento::NonCifrata]).is_err());
        // Il canale chiuso dopo il collegamento e' una caduta.
        assert_eq!(codice(vec![Evento::Connesso(true)]), Ok(USCITA_CADUTA));
        let (_tx, rx) = std::sync::mpsc::channel();
        assert!(attendi(&occhi, &rx, Duration::from_millis(10), || {})
            .unwrap_err()
            .contains("entro"));
    }
}
