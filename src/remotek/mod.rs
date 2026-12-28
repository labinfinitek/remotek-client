//! Codice del fork Remotek che non sta in upstream (REMOTEK.md).

#[cfg(any(target_os = "linux", all(windows, target_arch = "x86_64")))]
pub mod cli;
pub mod blocco;
pub mod destinazioni;
pub mod dichiarazione;
pub mod elementi;
#[cfg(not(target_os = "ios"))]
pub mod exec;
pub mod firma;
pub mod lasciapassare;
pub mod non_presidiato;
#[cfg(any(target_os = "android", all(test, target_os = "linux")))]
pub mod pty_android;
pub mod reinstallazione;
pub mod richieste;
pub mod scelta_terminale;
pub mod schermo;
pub mod script_al_login;
pub mod script_exec;
pub mod stampante;
pub mod token_terminale;
pub mod trascrizione;
pub mod tunnel;
pub mod uscita_terminale;
pub mod vista_cm;
