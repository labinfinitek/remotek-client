//! Il comando `elementi` del pilota (ADR-0039, fase B): l'elenco UI
//! Automation della finestra in primo piano chiesto al PC
//! (`crate::remotek::elementi`), i rettangoli riportati nell'immagine ridotta
//! e il centro di un elemento per `agisci`.

use super::{misure_ridotte, Monitor};
use crate::remotek::elementi::Elemento;
use std::time::Duration;

/// Quanto il pilota aspetta la risposta del PC con lo stesso `n`.
pub(super) const ATTESA_ELENCO: Duration = Duration::from_secs(3);

/// La richiesta dell'elenco al PC e le sue risposte: la sessione vera,
/// finta nei test.
pub(in crate::remotek::cli) trait Elenchi: Send {
    /// Manda la richiesta `n`; `false` se il PC non dichiara l'elenco.
    fn chiedi(&self, n: u64) -> bool;
    /// Il contenuto della prossima risposta del PC, se arriva entro `entro`.
    fn risposta(&self, entro: Duration) -> Option<Vec<u8>>;
    /// Butta le risposte arrivate prima di una richiesta nuova (risposte
    /// tardive a richieste scadute, anche malformate).
    fn svuota(&self);
}

/// Senza sessione (i test): l'elenco non e' disponibile.
#[cfg(test)]
pub(in crate::remotek::cli) struct SenzaElenchi;

#[cfg(test)]
impl Elenchi for SenzaElenchi {
    fn chiedi(&self, _: u64) -> bool {
        false
    }
    fn risposta(&self, _: Duration) -> Option<Vec<u8>> {
        None
    }
    fn svuota(&self) {}
}

/// L'ultimo elenco consegnato al pilota.
pub(super) struct Elenco {
    /// Il fotogramma consegnato con l'elenco: `agisci` deve portare questo.
    pub(super) fotogramma: u64,
    pub(super) elementi: Vec<Elemento>,
    /// Un `agisci` ha cambiato lo schermo dopo l'elenco.
    pub(super) vecchio: bool,
}

/// Dove sta un fotogramma sul PC: il monitor (origine e misure del PC, come
/// in `Pilota::al_pc`) e le misure vere del fotogramma.
#[derive(Clone, Copy, Debug)]
pub(super) struct Spazio {
    x: i64,
    y: i64,
    w: i64,
    h: i64,
    vw: u32,
    vh: u32,
}

impl Spazio {
    /// Senza il monitor (o con misure nulle) il PC e' il fotogramma.
    pub(super) fn nuovo(m: Option<&Monitor>, vw: u32, vh: u32) -> Self {
        match m {
            Some(m) if m.w > 0 && m.h > 0 => Self {
                x: m.x.into(),
                y: m.y.into(),
                w: m.w.into(),
                h: m.h.into(),
                vw,
                vh,
            },
            _ => Self {
                x: 0,
                y: 0,
                w: vw.into(),
                h: vh.into(),
                vw,
                vh,
            },
        }
    }

    /// Il centro di `r` (`[x, y, w, h]` sul PC) se sta nel monitor.
    fn centro_pc(&self, [x, y, w, h]: [i32; 4]) -> Option<(i64, i64)> {
        let c = (
            i64::from(x) + i64::from(w) / 2,
            i64::from(y) + i64::from(h) / 2,
        );
        let dentro =
            (self.x..self.x + self.w).contains(&c.0) && (self.y..self.y + self.h).contains(&c.1);
        dentro.then_some(c)
    }

    /// Il rettangolo di un elemento nell'immagine ridotta (`[x, y, w, h]`,
    /// tagliato al monitor); `None` se il centro e' fuori dal monitor.
    pub(super) fn r_img(&self, r: [i32; 4]) -> Option<[u32; 4]> {
        self.centro_pc(r)?;
        let (rw, rh) = misure_ridotte(self.vw, self.vh);
        let lato = |inizio: i32, lungo: i32, o: i64, n: i64, ridotta: u32| {
            let a = (i64::from(inizio) - o).clamp(0, n);
            let b = (i64::from(inizio) + i64::from(lungo) - o).clamp(0, n);
            let k = i64::from(ridotta);
            let a = a * k / n;
            let b = ((b * k + n - 1) / n).max(a + 1).min(k);
            (a as u32, (b - a) as u32)
        };
        let (x, w) = lato(r[0], r[2], self.x, self.w, rw);
        let (y, h) = lato(r[1], r[3], self.y, self.h, rh);
        Some([x, y, w, h])
    }

    /// Il centro di un elemento: il pixel vero del fotogramma (per la zona) e
    /// il punto sul PC; `None` se e' fuori dal monitor.
    pub(super) fn centro(&self, r: [i32; 4]) -> Option<((usize, usize), (i32, i32))> {
        let (cx, cy) = self.centro_pc(r)?;
        let vero = |c: i64, o: i64, n: i64, vera: u32| {
            ((c - o) * i64::from(vera) / n).min(i64::from(vera) - 1) as usize
        };
        let px = vero(cx, self.x, self.w, self.vw);
        let py = vero(cy, self.y, self.h, self.vh);
        Some(((px, py), (i32::try_from(cx).ok()?, i32::try_from(cy).ok()?)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn monitor(x: i32, y: i32, w: i32, h: i32) -> Monitor {
        Monitor { x, y, w, h }
    }

    #[test]
    fn due_monitor() {
        // Il fotogramma e' il secondo monitor, a destra del primo.
        let s = Spazio::nuovo(Some(&monitor(1920, 0, 1920, 1080)), 1920, 1080);
        let r = [1920 + 100, 200, 200, 50];
        assert_eq!(s.r_img(r), Some([66, 133, 134, 34]));
        assert_eq!(s.centro(r), Some(((200, 225), (2120, 225))));
        // Sul primo monitor: fuori.
        let primo = [100, 200, 200, 50];
        assert_eq!((s.r_img(primo), s.centro(primo)), (None, None));
        // A cavallo: il centro conta, il rettangolo si taglia al monitor.
        let cavallo = [1900, 0, 100, 10];
        assert_eq!(s.r_img(cavallo), Some([0, 0, 54, 7]));
        assert_eq!(s.centro(cavallo), Some(((30, 5), (1950, 5))));
        assert_eq!(s.r_img([1800, 0, 100, 10]), None);
    }

    #[test]
    fn monitor_a_origine_negativa() {
        let s = Spazio::nuovo(Some(&monitor(-1920, -200, 1920, 1080)), 1920, 1080);
        let r = [-1000, -100, 200, 100];
        assert_eq!(s.centro(r), Some(((1020, 150), (-900, -50))));
        assert_eq!(s.r_img(r), Some([613, 66, 134, 68]));
        // L'origine del PC (0, 0) e' fuori da questo monitor.
        assert_eq!(s.centro([0, 0, 10, 10]), None);
        // L'ultimo pixel resta dentro.
        assert_eq!(s.centro([-2, 878, 2, 2]), Some(((1919, 1079), (-1, 879))));
    }

    #[test]
    fn senza_monitor_il_pc_e_il_fotogramma() {
        let s = Spazio::nuovo(None, 1024, 768);
        assert_eq!(s.centro([10, 10, 20, 20]), Some(((20, 20), (20, 20))));
        assert_eq!(s.r_img([10, 10, 20, 20]), Some([10, 10, 20, 20]));
        let vuoto = Spazio::nuovo(Some(&monitor(0, 0, 0, 0)), 1024, 768);
        assert_eq!(vuoto.centro([10, 10, 20, 20]), Some(((20, 20), (20, 20))));
    }
}
