//! L'elenco UI Automation (ADR-0039, fase B): il PC Windows legge gli
//! elementi della finestra in primo piano (nome, tipo, rettangolo, stato) e
//! li manda al CLI in `Misc.PluginRequest` con `id` = `ID`, cosi' il pilota
//! clicca "sull'elemento 12" e legge i testi senza ricavarli dall'immagine.
//!
//! Qui la parte comune a tutti i sistemi: il messaggio, i limiti, il filtro
//! della raccolta (sopra un albero qualunque, finto nei test), il thread
//! delle letture e il controllo di quello che arriva dal PC. La lettura vera
//! (UI Automation) e' in `uia`, solo Windows; la risposta del PC al
//! controllante in `pc`.
//!
//! Password: di un elemento con `IsPassword` (o con `IsPassword` che non si
//! riesce a leggere) il valore non si chiede proprio; il filtro lo toglie
//! comunque prima di scrivere il JSON, e il CLI di nuovo quando lo riceve.

use serde_derive::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

pub mod pc;
#[cfg(windows)]
pub mod uia;

/// L'`id` di `Misc.PluginRequest` per richiesta e risposta.
pub const ID: &str = "remotek.elementi";
/// La versione del messaggio (`v`).
pub const VERSIONE: u32 = 1;
/// Gli elementi di un elenco, al massimo.
pub const MASSIMO_ELEMENTI: usize = 600;
/// I livelli sotto la finestra che si guardano, al massimo.
pub const MASSIMA_PROFONDITA: usize = 30;
/// Quanto aspetta chi chiede un elenco al thread delle letture.
pub const TEMPO_RICHIESTA: Duration = Duration::from_secs(2);
/// La raccolta si ferma tanto prima della scadenza e consegna un elenco
/// tagliato invece di `tempo_scaduto`.
pub const MARGINE_RACCOLTA: Duration = Duration::from_millis(300);
/// I caratteri di un nome (e di `id`, titolo e processo), al massimo.
pub const MASSIMO_NOME: usize = 200;
/// I caratteri di un valore, al massimo.
pub const MASSIMO_VALORE: usize = 500;
/// I byte di tutto il JSON di una risposta, al massimo.
pub const MASSIMO_JSON: usize = 256 * 1024;
/// I byte di una richiesta, al massimo.
const MASSIMA_RICHIESTA: usize = 256;
/// I caratteri del codice di un errore del PC, al massimo.
const MASSIMO_CODICE: usize = 40;

/// Il tipo di un elemento: un nome breve e stabile per il pilota.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tipo {
    Pulsante,
    Testo,
    Campo,
    Menu,
    Voce,
    Casella,
    Opzione,
    Combinata,
    Scheda,
    Riga,
    Cella,
    Albero,
    Link,
    Finestra,
    /// Anche ogni nome che questa versione non conosce.
    #[serde(other)]
    Altro,
}

/// Un elemento dell'elenco. `r` e' `[x, y, w, h]` in pixel fisici dello
/// schermo virtuale; `padre` e' l'indice del padre (0: la finestra).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Elemento {
    pub i: u32,
    pub padre: u32,
    pub tipo: Tipo,
    #[serde(default)]
    pub nome: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub r: [i32; 4],
    pub abilitato: bool,
    pub focus: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub valore: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selezionato: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spuntato: Option<bool>,
    #[serde(default, skip_serializing_if = "falso")]
    pub password: bool,
}

fn falso(b: &bool) -> bool {
    !*b
}

impl Elemento {
    /// I testi ai limiti e il valore tolto ai campi password; `true` se ha
    /// tagliato qualcosa.
    fn limita(&mut self) -> bool {
        if self.password {
            self.valore = None;
        }
        let mut tagliato = limita(&mut self.nome, MASSIMO_NOME);
        if let Some(id) = &mut self.id {
            tagliato |= limita(id, MASSIMO_NOME);
        }
        if let Some(v) = &mut self.valore {
            tagliato |= limita(v, MASSIMO_VALORE);
        }
        tagliato
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Finestra {
    pub titolo: String,
    pub processo: String,
}

impl Finestra {
    fn limita(&mut self) -> bool {
        limita(&mut self.titolo, MASSIMO_NOME) | limita(&mut self.processo, MASSIMO_NOME)
    }
}

/// Un elenco letto.
#[derive(Clone, Debug, PartialEq)]
pub struct Elenco {
    pub finestra: Finestra,
    pub elementi: Vec<Elemento>,
    /// Un limite (numero, profondita', tempo, byte, testi) ha tagliato.
    pub tagliato: bool,
}

/// La risposta alla richiesta `n`: un elenco o il codice di un errore.
#[derive(Clone, Debug, PartialEq)]
pub struct Risposta {
    pub n: u64,
    pub esito: Result<Elenco, String>,
}

impl Risposta {
    pub fn errore(n: u64, codice: &str) -> Self {
        Self {
            n,
            esito: Err(codice.to_owned()),
        }
    }

    /// Il JSON da mettere in `PluginRequest.content`.
    pub fn in_json(&self) -> Result<Vec<u8>, String> {
        let filo = match &self.esito {
            Ok(e) => FiloScritto::elenco(self.n, &e.finestra, &e.elementi, e.tagliato),
            Err(c) => FiloScritto {
                v: VERSIONE,
                n: self.n,
                finestra: None,
                elementi: None,
                tagliato: None,
                errore: Some(c),
            },
        };
        filo.in_json()
    }
}

/// Lo stesso `Filo` da scrivere, senza copiare l'elenco.
#[derive(Serialize)]
struct FiloScritto<'a> {
    v: u32,
    n: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    finestra: Option<&'a Finestra>,
    #[serde(skip_serializing_if = "Option::is_none")]
    elementi: Option<&'a [Elemento]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tagliato: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    errore: Option<&'a str>,
}

impl<'a> FiloScritto<'a> {
    fn elenco(n: u64, finestra: &'a Finestra, elementi: &'a [Elemento], tagliato: bool) -> Self {
        Self {
            v: VERSIONE,
            n,
            finestra: Some(finestra),
            elementi: Some(elementi),
            tagliato: Some(tagliato),
            errore: None,
        }
    }

    fn in_json(&self) -> Result<Vec<u8>, String> {
        serde_json::to_vec(self).map_err(|e| format!("elenco in JSON: {e}"))
    }
}

/// La risposta come viaggia: o `finestra`, `elementi` e `tagliato`, o `errore`.
#[derive(Deserialize)]
struct Filo {
    v: u32,
    n: u64,
    #[serde(default)]
    finestra: Option<Finestra>,
    #[serde(default)]
    elementi: Option<Vec<Elemento>>,
    #[serde(default)]
    tagliato: Option<bool>,
    #[serde(default)]
    errore: Option<String>,
}

#[derive(Deserialize)]
struct Richiesta {
    v: u32,
    n: u64,
}

/// La richiesta `n` da mettere in `PluginRequest.content`.
pub fn richiesta(n: u64) -> Vec<u8> {
    format!("{{\"v\":{VERSIONE},\"n\":{n}}}").into_bytes()
}

/// Il numero di una richiesta arrivata.
pub fn leggi_richiesta(dati: &[u8]) -> Result<u64, String> {
    if dati.len() > MASSIMA_RICHIESTA {
        return Err(format!("richiesta di {} byte", dati.len()));
    }
    let r: Richiesta = serde_json::from_slice(dati).map_err(|e| format!("richiesta: {e}"))?;
    if r.v != VERSIONE {
        return Err(format!("richiesta di versione {}", r.v));
    }
    Ok(r.n)
}

/// Il testo tagliato a `massimo` caratteri (sul confine di un carattere);
/// `true` se ha tagliato.
pub fn limita(testo: &mut String, massimo: usize) -> bool {
    match testo.char_indices().nth(massimo) {
        Some((i, _)) => {
            testo.truncate(i);
            true
        }
        None => false,
    }
}

/// Una risposta arrivata dal PC, non fidata: dimensione, numeri e testi
/// si controllano di nuovo. Quello che passa i limiti si taglia (e
/// `tagliato`); quello che non torna (indici, rettangoli, profondita',
/// codici) fa rifiutare tutta la risposta.
pub fn dal_pc(dati: &[u8]) -> Result<Risposta, String> {
    if dati.len() > MASSIMO_JSON {
        return Err(format!(
            "risposta di {} byte, oltre {MASSIMO_JSON}",
            dati.len()
        ));
    }
    let f: Filo = serde_json::from_slice(dati).map_err(|e| format!("risposta: {e}"))?;
    if f.v != VERSIONE {
        return Err(format!("risposta di versione {}", f.v));
    }
    let esito = match (f.finestra, f.elementi, f.tagliato, f.errore) {
        (None, None, None, Some(codice)) => {
            let buono = !codice.is_empty()
                && codice.len() <= MASSIMO_CODICE
                && codice
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
            if !buono {
                return Err("codice di errore non valido".to_owned());
            }
            Err(codice)
        }
        (Some(mut finestra), Some(mut elementi), Some(mut tagliato), None) => {
            tagliato |= finestra.limita();
            if elementi.len() > MASSIMO_ELEMENTI {
                elementi.truncate(MASSIMO_ELEMENTI);
                tagliato = true;
            }
            let mut profondita = vec![0usize; elementi.len() + 1];
            for (k, e) in elementi.iter_mut().enumerate() {
                let i = k + 1;
                if e.i as usize != i || e.padre as usize >= i {
                    return Err(format!("elemento {}: indici non validi", e.i));
                }
                profondita[i] = profondita[e.padre as usize] + 1;
                if profondita[i] > MASSIMA_PROFONDITA {
                    return Err(format!("elemento {i}: oltre {MASSIMA_PROFONDITA} livelli"));
                }
                let [x, y, w, h] = e.r;
                let dentro = |o: i32, l: i32| l > 0 && o.checked_add(l).is_some();
                if !dentro(x, w) || !dentro(y, h) {
                    return Err(format!("elemento {i}: rettangolo non valido"));
                }
                tagliato |= e.limita();
            }
            Ok(Elenco {
                finestra,
                elementi,
                tagliato,
            })
        }
        _ => return Err("risposta senza elenco ne' errore".to_owned()),
    };
    Ok(Risposta { n: f.n, esito })
}

/// Il desktop di input quando l'utente lavora; ogni altro (Winlogon, lo
/// screen saver) e' bloccato.
pub const DESKTOP_UTENTE: &str = "Default";
/// I processi della schermata di blocco e dell'accesso.
const PROCESSI_DI_BLOCCO: [&str; 2] = ["logonui.exe", "lockapp.exe"];

/// Il desktop di input (`None` se non si legge) o la sessione dicono
/// bloccato: nel dubbio, bloccato.
pub fn desktop_bloccato(desktop: Option<&str>, sessione_bloccata: bool) -> bool {
    sessione_bloccata || !desktop.is_some_and(|d| d.eq_ignore_ascii_case(DESKTOP_UTENTE))
}

/// Bloccato o no, prima di leggere la finestra in primo piano: il desktop di
/// input, la sessione e il nome del file del processo della finestra
/// (`None` o vuoto se non si legge).
pub fn bloccato(desktop: Option<&str>, sessione_bloccata: bool, processo: Option<&str>) -> bool {
    desktop_bloccato(desktop, sessione_bloccata)
        || match processo {
            Some(p) if !p.is_empty() => {
                PROCESSI_DI_BLOCCO.iter().any(|b| b.eq_ignore_ascii_case(p))
            }
            _ => true,
        }
}

/// Le proprieta' di un nodo, gia' lette (UI Automation: dalla cache).
#[derive(Clone, Debug, PartialEq)]
pub struct Proprieta {
    pub tipo: Tipo,
    pub nome: String,
    pub id: Option<String>,
    /// `[x, y, w, h]`; `None` se non c'e' o non si legge.
    pub r: Option<[i32; 4]>,
    pub fuori_schermo: bool,
    pub abilitato: bool,
    pub focus: bool,
    /// `None` se `IsPassword` non si legge: vale come password.
    pub password: Option<bool>,
    /// Il nodo ha un valore da chiedere (UI Automation: `ValuePattern`).
    pub ha_valore: bool,
    pub selezionato: Option<bool>,
    pub spuntato: Option<bool>,
}

/// Un nodo dell'albero: UI Automation, finto nei test.
pub trait Nodo: Sized {
    fn proprieta(&self) -> Proprieta;
    /// Chiesto solo se `password` e' `Some(false)` e `ha_valore`.
    fn valore(&self) -> Option<String>;
    fn figli(&self) -> Result<Vec<Self>, String>;
}

/// La parte comune di due rettangoli `[x, y, w, h]`; `None` se vuota.
pub fn interseca(a: [i32; 4], b: [i32; 4]) -> Option<[i32; 4]> {
    let fine = |o: i32, l: i32| i64::from(o) + i64::from(l.max(0));
    let x0 = a[0].max(b[0]);
    let y0 = a[1].max(b[1]);
    let x1 = fine(a[0], a[2]).min(fine(b[0], b[2]));
    let y1 = fine(a[1], a[3]).min(fine(b[1], b[3]));
    let w = i32::try_from(x1 - i64::from(x0)).ok().filter(|w| *w > 0)?;
    let h = i32::try_from(y1 - i64::from(y0)).ok().filter(|h| *h > 0)?;
    Some([x0, y0, w, h])
}

struct Raccolta<'a> {
    schermo: [i32; 4],
    /// La raccolta si ferma qui (la scadenza meno `MARGINE_RACCOLTA`).
    fine: Instant,
    ora: &'a dyn Fn() -> Instant,
    elementi: Vec<Elemento>,
    byte: usize,
    budget: usize,
    tagliato: bool,
    finito: bool,
}

impl Raccolta<'_> {
    fn ferma(&mut self) {
        (self.tagliato, self.finito) = (true, true);
    }

    /// I figli di `nodo` (a `profondita`), in ordine, e i loro discendenti.
    fn visita<N: Nodo>(&mut self, nodo: &N, padre: u32, profondita: usize) {
        if self.finito {
            return;
        }
        if (self.ora)() >= self.fine {
            return self.ferma();
        }
        let figli = match nodo.figli() {
            Ok(f) => f,
            Err(e) => {
                // Un elemento sparito o un programma che non risponde: il
                // resto dell'elenco serve lo stesso.
                hbb_common::log::debug!("elementi: figli non letti: {e}");
                self.tagliato = true;
                return;
            }
        };
        if !figli.is_empty() && profondita >= MASSIMA_PROFONDITA {
            self.tagliato = true;
            return;
        }
        for figlio in &figli {
            if self.finito {
                return;
            }
            let p = figlio.proprieta();
            // IsPassword illeggibile vale come password.
            let password = p.password != Some(false);
            let indice = self.aggiungi(figlio, p, padre).unwrap_or(padre);
            // Dentro un campo password non si scende: i nomi dei figli
            // potrebbero ripetere il testo.
            if !password {
                self.visita(figlio, indice, profondita + 1);
            }
        }
    }

    /// Il nodo (con le sue proprieta' `p`) nell'elenco, se si vede: il suo
    /// indice.
    fn aggiungi<N: Nodo>(&mut self, nodo: &N, p: Proprieta, padre: u32) -> Option<u32> {
        if p.fuori_schermo {
            return None;
        }
        let r = interseca(p.r?, self.schermo)?;
        let id = p.id.filter(|id| !id.is_empty());
        if p.tipo == Tipo::Altro && p.nome.trim().is_empty() && id.is_none() && !p.ha_valore {
            return None;
        }
        if self.elementi.len() >= MASSIMO_ELEMENTI {
            self.ferma();
            return None;
        }
        // IsPassword illeggibile vale come password: il valore non si chiede.
        let password = p.password != Some(false);
        let valore = if p.ha_valore && !password {
            nodo.valore()
        } else {
            None
        };
        let i = self.elementi.len() as u32 + 1;
        let mut e = Elemento {
            i,
            padre,
            tipo: p.tipo,
            nome: p.nome,
            id,
            r,
            abilitato: p.abilitato,
            focus: p.focus,
            valore,
            selezionato: p.selezionato,
            spuntato: p.spuntato,
            password,
        };
        self.tagliato |= e.limita();
        // Un elemento che non si scrive in JSON ferma la raccolta come il budget.
        let byte = serde_json::to_vec(&e).map_or(usize::MAX, |v| v.len() + 1);
        if byte > self.budget.saturating_sub(self.byte) {
            self.ferma();
            return None;
        }
        self.byte += byte;
        self.elementi.push(e);
        Some(i)
    }
}

/// L'elenco della finestra `radice` per la richiesta `n`: `schermo` e' lo
/// schermo virtuale `[x, y, w, h]`, `scadenza` quella della richiesta.
pub fn raccogli<N: Nodo>(
    n: u64,
    radice: &N,
    mut finestra: Finestra,
    schermo: [i32; 4],
    scadenza: Instant,
    ora: &dyn Fn() -> Instant,
) -> Risposta {
    let mut tagliato = finestra.limita();
    // Il JSON senza elementi; ogni elemento costa i suoi byte e una virgola.
    let budget = match FiloScritto::elenco(n, &finestra, &[], true).in_json() {
        Ok(v) => MASSIMO_JSON.saturating_sub(v.len()),
        Err(e) => {
            hbb_common::log::warn!("elementi: {e}");
            return Risposta::errore(n, "errore_interno");
        }
    };
    let mut r = Raccolta {
        schermo,
        fine: scadenza.checked_sub(MARGINE_RACCOLTA).unwrap_or(scadenza),
        ora,
        elementi: Vec::new(),
        byte: 0,
        budget,
        tagliato: false,
        finito: false,
    };
    r.visita(radice, 0, 0);
    tagliato |= r.tagliato;
    Risposta {
        n,
        esito: Ok(Elenco {
            finestra,
            elementi: r.elementi,
            tagliato,
        }),
    }
}

/// Una lettura: UI Automation, finta nei test. Vive nel thread delle letture.
pub trait Lettura {
    fn leggi(&mut self, n: u64, scadenza: Instant) -> Risposta;
}

/// Crea la `Lettura` dentro il thread (su Windows dopo `CoInitializeEx`).
pub type Avvio = Arc<dyn Fn() -> Box<dyn Lettura> + Send + Sync>;

struct Lavoro {
    n: u64,
    scadenza: Instant,
    risposta: Sender<Risposta>,
}

/// Rimette libero il thread anche se la lettura va in panic.
struct Libera(Arc<AtomicBool>);

impl Drop for Libera {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

/// Un thread dedicato, una lettura alla volta: chi chiede aspetta al massimo
/// `TEMPO_RICHIESTA` (poi `tempo_scaduto`), e finche' il thread e' occupato
/// (anche da una lettura gia' scaduta e appesa) le richieste nuove ricevono
/// `occupato`. Mai un thread in piu' per richiesta: uno nuovo solo se il
/// precedente e' morto.
pub struct Lettore {
    avvio: Avvio,
    lavori: Mutex<Option<Sender<Lavoro>>>,
    occupato: Arc<AtomicBool>,
}

impl Lettore {
    pub fn nuovo(avvio: Avvio) -> Self {
        Self {
            avvio,
            lavori: Mutex::new(None),
            occupato: Arc::new(AtomicBool::new(false)),
        }
    }

    /// L'elenco per la richiesta `n` (blocca al massimo `TEMPO_RICHIESTA`).
    pub fn chiedi(&self, n: u64) -> Risposta {
        if self.occupato.swap(true, Ordering::AcqRel) {
            return Risposta::errore(n, "occupato");
        }
        let (tx, rx) = mpsc::channel();
        let lavoro = Lavoro {
            n,
            scadenza: Instant::now() + TEMPO_RICHIESTA,
            risposta: tx,
        };
        if let Err(e) = self.manda(lavoro) {
            self.occupato.store(false, Ordering::Release);
            hbb_common::log::warn!("elementi: {e}");
            return Risposta::errore(n, "errore_interno");
        }
        rx.recv_timeout(TEMPO_RICHIESTA)
            .unwrap_or_else(|_| Risposta::errore(n, "tempo_scaduto"))
    }

    /// Il lavoro al thread; se il thread non c'e' (o e' morto) ne parte uno.
    fn manda(&self, lavoro: Lavoro) -> Result<(), String> {
        let mut lavori = self.lavori.lock().unwrap_or_else(PoisonError::into_inner);
        let lavoro = match lavori.as_ref() {
            Some(l) => match l.send(lavoro) {
                Ok(()) => return Ok(()),
                Err(mpsc::SendError(l)) => l,
            },
            None => lavoro,
        };
        let (tx, rx) = mpsc::channel::<Lavoro>();
        let (avvio, occupato) = (self.avvio.clone(), self.occupato.clone());
        std::thread::Builder::new()
            .name("remotek-elementi".to_owned())
            .spawn(move || {
                let mut lettura = avvio();
                for l in rx {
                    let libera = Libera(occupato.clone());
                    let r = lettura.leggi(l.n, l.scadenza);
                    drop(libera);
                    if l.risposta.send(r).is_err() {
                        hbb_common::log::debug!("elementi: lettura {} finita dopo il tempo", l.n);
                    }
                }
            })
            .map_err(|e| format!("thread delle letture: {e}"))?;
        tx.send(lavoro)
            .map_err(|_| "thread delle letture uscito subito".to_owned())?;
        *lavori = Some(tx);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    /// Un nodo finto: le proprieta', il valore e i figli; tiene i nomi dei
    /// nodi a cui e' stato chiesto il valore.
    #[derive(Clone)]
    struct Finto {
        p: Proprieta,
        valore: Option<String>,
        figli: Result<Vec<Finto>, String>,
        chiesti: Rc<RefCell<Vec<String>>>,
    }

    fn proprieta(tipo: Tipo, nome: &str, r: [i32; 4]) -> Proprieta {
        Proprieta {
            tipo,
            nome: nome.to_owned(),
            id: None,
            r: Some(r),
            fuori_schermo: false,
            abilitato: true,
            focus: false,
            password: Some(false),
            ha_valore: false,
            selezionato: None,
            spuntato: None,
        }
    }

    impl Nodo for Finto {
        fn proprieta(&self) -> Proprieta {
            self.p.clone()
        }
        fn valore(&self) -> Option<String> {
            self.chiesti.borrow_mut().push(self.p.nome.clone());
            self.valore.clone()
        }
        fn figli(&self) -> Result<Vec<Self>, String> {
            self.figli.clone()
        }
    }

    struct Albero(Rc<RefCell<Vec<String>>>);

    impl Albero {
        fn nuovo() -> Self {
            Self(Rc::default())
        }
        fn nodo(&self, p: Proprieta, figli: Vec<Finto>) -> Finto {
            Finto {
                p,
                valore: None,
                figli: Ok(figli),
                chiesti: self.0.clone(),
            }
        }
        fn campo(&self, nome: &str, valore: &str, password: Option<bool>) -> Finto {
            let mut p = proprieta(Tipo::Campo, nome, [10, 10, 100, 20]);
            (p.password, p.ha_valore) = (password, true);
            let mut n = self.nodo(p, Vec::new());
            n.valore = Some(valore.to_owned());
            n
        }
    }

    const SCHERMO: [i32; 4] = [0, 0, 1920, 1080];

    fn finestra() -> Finestra {
        Finestra {
            titolo: "Accesso".to_owned(),
            processo: "app.exe".to_owned(),
        }
    }

    fn leggi(radice: &Finto) -> Elenco {
        let ora = Instant::now;
        raccogli(
            7,
            radice,
            finestra(),
            SCHERMO,
            Instant::now() + TEMPO_RICHIESTA,
            &ora,
        )
        .esito
        .unwrap()
    }

    #[test]
    fn la_password_non_si_chiede_e_non_compare() {
        let a = Albero::nuovo();
        let radice = a.nodo(
            proprieta(Tipo::Finestra, "Accesso", SCHERMO),
            vec![
                a.campo("Utente", "mario", Some(false)),
                a.campo("Password", "Segreta!123", Some(true)),
                a.campo("PIN", "Riservato456", None),
            ],
        );
        let e = leggi(&radice);
        assert_eq!(*a.0.borrow(), ["Utente"]);
        assert_eq!(e.elementi.len(), 3);
        assert_eq!(e.elementi[0].valore.as_deref(), Some("mario"));
        assert!(!e.elementi[0].password);
        for p in &e.elementi[1..] {
            assert!(p.password && p.valore.is_none(), "{p:?}");
        }
        let json = String::from_utf8(Risposta { n: 7, esito: Ok(e) }.in_json().unwrap()).unwrap();
        assert!(
            !json.contains("Segreta") && !json.contains("Riservato"),
            "{json}"
        );
        assert!(json.contains(r#""password":true"#));
        // La difesa doppia: anche un valore arrivato col flag si toglie.
        let mut e = Elemento {
            i: 1,
            padre: 0,
            tipo: Tipo::Campo,
            nome: String::new(),
            id: None,
            r: [0, 0, 1, 1],
            abilitato: true,
            focus: false,
            valore: Some("Segreta".to_owned()),
            selezionato: None,
            spuntato: None,
            password: true,
        };
        e.limita();
        assert_eq!(e.valore, None);
    }

    #[test]
    fn dentro_un_campo_password_non_si_scende() {
        let a = Albero::nuovo();
        let figlio = |nome: &str| a.nodo(proprieta(Tipo::Testo, nome, [12, 12, 50, 10]), vec![]);
        let mut password = a.campo("Password", "Segreta!123", Some(true));
        password.figli = Ok(vec![figlio("Segreta!123")]);
        let mut illeggibile = a.campo("PIN", "Riservato456", None);
        illeggibile.figli = Ok(vec![figlio("Riservato456")]);
        let mut utente = a.campo("Utente", "mario", Some(false));
        utente.figli = Ok(vec![figlio("suggerimento")]);
        let radice = a.nodo(
            proprieta(Tipo::Finestra, "Accesso", SCHERMO),
            vec![password, illeggibile, utente],
        );
        let e = leggi(&radice);
        let nomi: Vec<&str> = e.elementi.iter().map(|e| e.nome.as_str()).collect();
        assert_eq!(nomi, ["Password", "PIN", "Utente", "suggerimento"]);
        assert_eq!(*a.0.borrow(), ["Utente"]);
        let json = String::from_utf8(Risposta { n: 1, esito: Ok(e) }.in_json().unwrap()).unwrap();
        assert!(
            !json.contains("Segreta") && !json.contains("Riservato"),
            "{json}"
        );
    }

    #[test]
    fn bloccato_nel_dubbio() {
        let lavoro = Some("Default");
        assert!(!bloccato(lavoro, false, Some("app.exe")));
        assert!(!bloccato(Some("default"), false, Some("APP.EXE")));
        assert!(!desktop_bloccato(lavoro, false));
        for (desktop, sessione, processo) in [
            (None, false, Some("app.exe")),
            (Some("Winlogon"), false, Some("app.exe")),
            (Some("Screen-saver"), false, Some("app.exe")),
            (lavoro, true, Some("app.exe")),
            (lavoro, false, None),
            (lavoro, false, Some("")),
            (lavoro, false, Some("LogonUI.exe")),
            (lavoro, false, Some("logonui.EXE")),
            (lavoro, false, Some("LockApp.exe")),
            (lavoro, false, Some("LOCKAPP.EXE")),
        ] {
            assert!(
                bloccato(desktop, sessione, processo),
                "{desktop:?} {sessione} {processo:?}"
            );
        }
        assert!(desktop_bloccato(None, false));
        assert!(desktop_bloccato(Some("Winlogon"), false));
        assert!(desktop_bloccato(lavoro, true));
    }

    #[test]
    fn fuori_vuoti_e_senza_rettangolo_restano_fuori_ma_i_figli_si_guardano() {
        let a = Albero::nuovo();
        let pulsante = |nome: &str| a.nodo(proprieta(Tipo::Pulsante, nome, [5, 5, 10, 10]), vec![]);
        let mut fuori = proprieta(Tipo::Pulsante, "Fuori", [5, 5, 10, 10]);
        fuori.fuori_schermo = true;
        let mut senza = proprieta(Tipo::Pulsante, "Senza", [0; 4]);
        senza.r = None;
        let radice = a.nodo(
            proprieta(Tipo::Finestra, "W", SCHERMO),
            vec![
                a.nodo(fuori, vec![pulsante("A")]),
                a.nodo(senza, vec![pulsante("B")]),
                a.nodo(
                    proprieta(Tipo::Pulsante, "Vuoto", [5, 5, 0, 10]),
                    vec![pulsante("C")],
                ),
                a.nodo(
                    proprieta(Tipo::Altro, " ", [0, 0, 50, 50]),
                    vec![pulsante("D")],
                ),
                a.nodo(
                    proprieta(Tipo::Pulsante, "Lontano", [5000, 5, 10, 10]),
                    vec![],
                ),
                a.nodo(
                    proprieta(Tipo::Menu, "Mezzo", [-50, -50, 100, 100]),
                    vec![pulsante("E")],
                ),
            ],
        );
        let e = leggi(&radice);
        let nomi: Vec<(&str, u32, u32)> = e
            .elementi
            .iter()
            .map(|e| (e.nome.as_str(), e.i, e.padre))
            .collect();
        assert_eq!(
            nomi,
            [
                ("A", 1, 0),
                ("B", 2, 0),
                ("C", 3, 0),
                ("D", 4, 0),
                ("Mezzo", 5, 0),
                ("E", 6, 5)
            ]
        );
        // Tagliato al bordo dello schermo.
        assert_eq!(e.elementi[4].r, [0, 0, 50, 50]);
        assert!(!e.tagliato);
    }

    #[test]
    fn i_limiti_uno_per_uno() {
        let a = Albero::nuovo();
        let p = |n: usize| {
            a.nodo(
                proprieta(Tipo::Pulsante, &format!("P{n}"), [1, 1, 5, 5]),
                vec![],
            )
        };
        // Numero.
        let radice = a.nodo(
            proprieta(Tipo::Finestra, "W", SCHERMO),
            (0..MASSIMO_ELEMENTI + 5).map(p).collect(),
        );
        let e = leggi(&radice);
        assert_eq!((e.elementi.len(), e.tagliato), (MASSIMO_ELEMENTI, true));
        let radice = a.nodo(
            proprieta(Tipo::Finestra, "W", SCHERMO),
            (0..MASSIMO_ELEMENTI).map(p).collect(),
        );
        assert!(!leggi(&radice).tagliato);
        // Profondita': una catena di 40 livelli si ferma a 30.
        let mut catena = p(0);
        for k in 1..40 {
            catena = a.nodo(
                proprieta(Tipo::Pulsante, &format!("L{k}"), [1, 1, 5, 5]),
                vec![catena],
            );
        }
        let e = leggi(&a.nodo(proprieta(Tipo::Finestra, "W", SCHERMO), vec![catena]));
        assert_eq!((e.elementi.len(), e.tagliato), (MASSIMA_PROFONDITA, true));
        // Testi: nome e valore.
        let mut lungo = a.campo(&"n".repeat(300), &"v".repeat(900), Some(false));
        lungo.p.id = Some("i".repeat(250));
        let e = leggi(&a.nodo(
            proprieta(Tipo::Finestra, &"t".repeat(201), SCHERMO),
            vec![lungo],
        ));
        let x = &e.elementi[0];
        assert_eq!(x.nome.chars().count(), MASSIMO_NOME);
        assert_eq!(x.id.as_ref().unwrap().chars().count(), MASSIMO_NOME);
        assert_eq!(x.valore.as_ref().unwrap().chars().count(), MASSIMO_VALORE);
        assert!(e.tagliato);
        // Byte: 600 valori lunghi passerebbero 256 KiB.
        let pieni: Vec<Finto> = (0..MASSIMO_ELEMENTI)
            .map(|_| a.campo("c", &"x".repeat(MASSIMO_VALORE), Some(false)))
            .collect();
        let r = raccogli(
            1,
            &a.nodo(proprieta(Tipo::Finestra, "W", SCHERMO), pieni),
            finestra(),
            SCHERMO,
            Instant::now() + TEMPO_RICHIESTA,
            &Instant::now,
        );
        let json = r.in_json().unwrap();
        assert!(json.len() <= MASSIMO_JSON, "{}", json.len());
        let e = r.esito.unwrap();
        assert!(e.tagliato && e.elementi.len() < MASSIMO_ELEMENTI);
        assert!(json.len() > MASSIMO_JSON - 1000, "{}", json.len());
    }

    #[test]
    fn il_tempo_ferma_la_raccolta_e_i_figli_illeggibili_tagliano() {
        let a = Albero::nuovo();
        let figli: Vec<Finto> = (0..10)
            .map(|k| {
                a.nodo(
                    proprieta(Tipo::Pulsante, &format!("P{k}"), [1, 1, 5, 5]),
                    vec![a.nodo(proprieta(Tipo::Testo, "t", [1, 1, 2, 2]), vec![])],
                )
            })
            .collect();
        let radice = a.nodo(proprieta(Tipo::Finestra, "W", SCHERMO), figli);
        // Un orologio che avanza di 100 ms a ogni lettura dei figli.
        let t0 = Instant::now();
        let passi = std::cell::Cell::new(0u32);
        let ora = || {
            passi.set(passi.get() + 1);
            t0 + Duration::from_millis(100) * passi.get()
        };
        let r = raccogli(3, &radice, finestra(), SCHERMO, t0 + TEMPO_RICHIESTA, &ora);
        let e = r.esito.unwrap();
        assert!(e.tagliato);
        // Si ferma a scadenza meno il margine: 17 letture di figli.
        assert_eq!(passi.get(), 17);
        assert!(e.elementi.len() < 20);
        let mut rotto = a.nodo(proprieta(Tipo::Pulsante, "Rotto", [1, 1, 5, 5]), vec![]);
        rotto.figli = Err("UIA_E_ELEMENTNOTAVAILABLE".to_owned());
        let e = leggi(&a.nodo(
            proprieta(Tipo::Finestra, "W", SCHERMO),
            vec![rotto, a.campo("dopo", "", Some(false))],
        ));
        assert_eq!((e.elementi.len(), e.tagliato), (2, true));
    }

    #[test]
    fn taglio_sul_confine_dei_caratteri() {
        let mut t = "perche' cosi' e' gia' tutto a posto: è là, più giù".to_owned();
        let mut accenti = "àèìòù".repeat(50);
        assert!(limita(&mut accenti, MASSIMO_NOME));
        assert_eq!(accenti.chars().count(), MASSIMO_NOME);
        assert!(accenti.ends_with('ù'));
        assert!(!limita(&mut t, 100));
        let mut emoji = "ab👍🏽c".to_owned();
        assert!(limita(&mut emoji, 3));
        assert_eq!(emoji, "ab👍");
    }

    fn elemento_json(i: u32, padre: u32) -> String {
        format!(
            r#"{{"i":{i},"padre":{padre},"tipo":"pulsante","nome":"P{i}","r":[0,0,10,10],"abilitato":true,"focus":false}}"#
        )
    }

    fn risposta_json(n: u64, elementi: &[String]) -> Vec<u8> {
        format!(
            r#"{{"v":1,"n":{n},"finestra":{{"titolo":"W","processo":"p.exe"}},"elementi":[{}],"tagliato":false}}"#,
            elementi.join(",")
        )
        .into_bytes()
    }

    #[test]
    fn la_risposta_del_pc_si_controlla() {
        let buona = risposta_json(4, &[elemento_json(1, 0), elemento_json(2, 1)]);
        let r = dal_pc(&buona).unwrap();
        assert_eq!(r.n, 4);
        assert_eq!(r.esito.as_ref().unwrap().elementi.len(), 2);
        // Andata e ritorno.
        assert_eq!(dal_pc(&r.in_json().unwrap()).unwrap(), r);
        let errore = dal_pc(br#"{"v":1,"n":4,"errore":"schermo_bloccato"}"#).unwrap();
        assert_eq!(errore.esito, Err("schermo_bloccato".to_owned()));
        // Tipi che non conosciamo: altro.
        let ignoto = risposta_json(1, &[elemento_json(1, 0).replace("pulsante", "astronave")]);
        assert_eq!(
            dal_pc(&ignoto).unwrap().esito.unwrap().elementi[0].tipo,
            Tipo::Altro
        );
        for cattiva in [
            b"non json".to_vec(),
            br#"{"v":2,"n":4,"errore":"x"}"#.to_vec(),
            br#"{"v":1,"n":4}"#.to_vec(),
            br#"{"v":1,"n":4,"errore":"Maiuscolo"}"#.to_vec(),
            br#"{"v":1,"n":-1,"errore":"x"}"#.to_vec(),
            risposta_json(4, &[elemento_json(2, 0)]),
            risposta_json(4, &[elemento_json(1, 1)]),
            risposta_json(
                4,
                &[elemento_json(1, 0).replace("[0,0,10,10]", "[0,0,0,10]")],
            ),
            risposta_json(
                4,
                &[elemento_json(1, 0).replace("[0,0,10,10]", "[2147483647,0,10,10]")],
            ),
            risposta_json(
                4,
                &[elemento_json(1, 0).replace("[0,0,10,10]", "[0,0,10,99999999999]")],
            ),
            risposta_json(4, &[elemento_json(1, 0).replace("\"i\":1", "\"i\":\"1\"")]),
        ] {
            assert!(
                dal_pc(&cattiva).is_err(),
                "{}",
                String::from_utf8_lossy(&cattiva)
            );
        }
        // Troppo profonda.
        let catena: Vec<String> = (1..=31).map(|i| elemento_json(i, i - 1)).collect();
        assert!(dal_pc(&risposta_json(1, &catena))
            .unwrap_err()
            .contains("livelli"));
        assert!(dal_pc(&risposta_json(1, &catena[..30])).is_ok());
        // Enorme.
        let enorme = vec![b' '; MASSIMO_JSON + 1];
        assert!(dal_pc(&enorme).unwrap_err().contains("oltre"));
    }

    #[test]
    fn dal_pc_si_taglia_ai_limiti_e_si_toglie_la_password() {
        let mut elementi: Vec<String> = (1..=MASSIMO_ELEMENTI as u32 + 3)
            .map(|i| elemento_json(i, 0))
            .collect();
        elementi[0] = elementi[0].replace(
            "\"nome\":\"P1\"",
            &format!(
                "\"nome\":\"{}\",\"valore\":\"Segreta\",\"password\":true",
                "è".repeat(300)
            ),
        );
        let r = dal_pc(&risposta_json(1, &elementi)).unwrap();
        let e = r.esito.unwrap();
        assert!(e.tagliato);
        assert_eq!(e.elementi.len(), MASSIMO_ELEMENTI);
        assert_eq!(e.elementi[0].nome.chars().count(), MASSIMO_NOME);
        assert_eq!(e.elementi[0].valore, None);
        assert!(e.elementi[0].password);
    }

    #[test]
    fn richiesta_andata_e_ritorno() {
        assert_eq!(richiesta(42), br#"{"v":1,"n":42}"#);
        assert_eq!(leggi_richiesta(&richiesta(42)), Ok(42));
        assert!(leggi_richiesta(br#"{"v":2,"n":1}"#).is_err());
        assert!(leggi_richiesta(&[b' '; 300]).is_err());
        assert!(leggi_richiesta(b"{}").is_err());
    }

    /// Una lettura che aspetta il via dal test prima di rispondere.
    struct Lenta(Arc<Mutex<mpsc::Receiver<()>>>);

    impl Lettura for Lenta {
        fn leggi(&mut self, n: u64, _: Instant) -> Risposta {
            self.0.lock().unwrap().recv().unwrap();
            Risposta {
                n,
                esito: Ok(Elenco {
                    finestra: finestra(),
                    elementi: Vec::new(),
                    tagliato: false,
                }),
            }
        }
    }

    #[test]
    fn tempo_scaduto_occupato_e_un_solo_thread() {
        let (via, attesa) = mpsc::channel();
        let attesa = Arc::new(Mutex::new(attesa));
        let avvii = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let (a2, c2) = (attesa.clone(), avvii.clone());
        let lettore = Lettore::nuovo(Arc::new(move || {
            c2.fetch_add(1, Ordering::SeqCst);
            Box::new(Lenta(a2.clone())) as Box<dyn Lettura>
        }));
        // Pronta: risponde.
        via.send(()).unwrap();
        assert!(lettore.chiedi(1).esito.is_ok());
        // Appesa: tempo scaduto dopo 2 s, poi occupato finche' non finisce.
        let t = Instant::now();
        assert_eq!(lettore.chiedi(2).esito, Err("tempo_scaduto".to_owned()));
        assert!(t.elapsed() >= TEMPO_RICHIESTA);
        assert_eq!(lettore.chiedi(3).esito, Err("occupato".to_owned()));
        via.send(()).unwrap();
        // La lettura 2 finisce, il thread torna libero.
        let t = Instant::now();
        while lettore.occupato.load(Ordering::Acquire) {
            assert!(t.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(5));
        }
        via.send(()).unwrap();
        let r = lettore.chiedi(4);
        assert_eq!((r.n, r.esito.is_ok()), (4, true));
        assert_eq!(avvii.load(Ordering::SeqCst), 1);
    }
}
