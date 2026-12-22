//! Il PC e' bloccato per l'input dell'agente (ADR-0039, fase B): schermata
//! di blocco, prima dell'accesso, desktop sicuro (UAC). Un punto solo per la
//! lettura su Windows ([`leggi`], [`desktop_di_input`]) e una funzione pura
//! per la decisione ([`bloccato`]): ogni cosa che non si legge vale bloccato.
//!
//! La lettura e' nostra, non quella di `crate::platform` (`is_prelogin`,
//! `is_locked`, `is_logon_ui`, `desktop_changed`), che con la sessione o lo
//! stato illeggibili risponde "libero", e `desktop_changed` confronta il
//! desktop di input con quello del thread che chiede, che nessuno garantisce
//! sia `Default` (`--server` parte senza `lpDesktop`, src/platform/windows.cc).
//! Qui il desktop di input si legge per nome, con la regola di
//! `elementi::desktop_bloccato`. Il modulo Windows usa solo `windows` e std:
//! si controlla anche da solo, per `x86_64-pc-windows-msvc`.

/// Quello che si e' letto del PC; `None`: non letto.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Lettura {
    /// La sessione del processo.
    pub sessione: Option<u32>,
    /// L'utente della sessione (vuoto o `SYSTEM`: prima dell'accesso).
    pub utente: Option<String>,
    /// La sessione e' bloccata (WTS).
    pub sessione_bloccata: Option<bool>,
    /// Il nome del desktop di input (`Default`, `Winlogon`...).
    pub desktop: Option<String>,
    /// `LogonUI.exe` gira nella sessione.
    pub logon_ui: Option<bool>,
}

/// Bloccato, nel dubbio: sessione, utente, blocco, desktop o LogonUI
/// illeggibili; prima dell'accesso; sessione bloccata; desktop di input
/// diverso da `Default`; LogonUI nella sessione. Libero solo con tutto letto
/// e libero.
pub fn bloccato(l: &Lettura) -> bool {
    let prima_dell_accesso = l
        .utente
        .as_deref()
        .map_or(true, |u| u.is_empty() || u.eq_ignore_ascii_case("SYSTEM"));
    l.sessione.is_none()
        || prima_dell_accesso
        || l.sessione_bloccata != Some(false)
        || super::elementi::desktop_bloccato(l.desktop.as_deref(), false)
        || l.logon_ui != Some(false)
}

#[cfg(windows)]
pub use windows_lettura::{desktop_di_input, leggi};

#[cfg(windows)]
mod windows_lettura {
    use super::Lettura;
    use windows::core::PWSTR;
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    use windows::Win32::System::RemoteDesktop::{
        ProcessIdToSessionId, WTSFreeMemory, WTSQuerySessionInformationW, WTSSessionInfoEx,
        WTSUserName, WTSINFOEXW, WTS_INFO_CLASS, WTS_SESSIONSTATE_LOCK, WTS_SESSIONSTATE_UNLOCK,
    };
    use windows::Win32::System::StationsAndDesktops::{
        CloseDesktop, GetUserObjectInformationW, OpenInputDesktop, DESKTOP_CONTROL_FLAGS,
        DESKTOP_READOBJECTS, UOI_NAME,
    };
    use windows::Win32::System::Threading::GetCurrentProcessId;

    /// Legge tutto, ogni parte per conto suo.
    pub fn leggi() -> Lettura {
        let sessione = sessione_di(unsafe { GetCurrentProcessId() });
        Lettura {
            sessione,
            utente: sessione.and_then(utente),
            sessione_bloccata: sessione.and_then(sessione_bloccata),
            desktop: desktop_di_input(),
            logon_ui: sessione.and_then(logon_ui),
        }
    }

    fn sessione_di(pid: u32) -> Option<u32> {
        let mut sid = 0;
        unsafe { ProcessIdToSessionId(pid, &mut sid) }
            .ok()
            .map(|()| sid)
    }

    /// Un'informazione WTS della sessione: i byte restituiti, liberati dopo
    /// `f`.
    fn wts<T>(
        sid: u32,
        classe: WTS_INFO_CLASS,
        f: impl FnOnce(PWSTR, u32) -> Option<T>,
    ) -> Option<T> {
        let mut buf = PWSTR::null();
        let mut n = 0u32;
        unsafe { WTSQuerySessionInformationW(None, sid, classe, &mut buf, &mut n) }.ok()?;
        if buf.is_null() {
            return None;
        }
        let r = f(buf, n);
        unsafe { WTSFreeMemory(buf.0.cast()) };
        r
    }

    fn utente(sid: u32) -> Option<String> {
        wts(sid, WTSUserName, |buf, _| unsafe { buf.to_string() }.ok())
    }

    /// `Some(vero)` bloccata, `Some(falso)` sbloccata; lo stato sconosciuto
    /// o un'altra forma della risposta: `None`.
    fn sessione_bloccata(sid: u32) -> Option<bool> {
        wts(sid, WTSSessionInfoEx, |buf, n| {
            if (n as usize) < std::mem::size_of::<WTSINFOEXW>() {
                return None;
            }
            let info = unsafe { &*(buf.0 as *const WTSINFOEXW) };
            if info.Level != 1 {
                return None;
            }
            match unsafe { info.Data.WTSInfoExLevel1.SessionFlags } as u32 {
                WTS_SESSIONSTATE_LOCK => Some(true),
                WTS_SESSIONSTATE_UNLOCK => Some(false),
                _ => None,
            }
        })
    }

    /// Il nome del desktop di input; `None` se non si apre o non si legge.
    pub fn desktop_di_input() -> Option<String> {
        let d = unsafe { OpenInputDesktop(DESKTOP_CONTROL_FLAGS(0), false, DESKTOP_READOBJECTS) }
            .ok()?;
        let mut nome = [0u16; 64];
        let letto = unsafe {
            GetUserObjectInformationW(
                HANDLE(d.0),
                UOI_NAME,
                Some(nome.as_mut_ptr().cast()),
                (nome.len() * 2) as u32,
                None,
            )
        };
        // Un handle che non si chiude non cambia la lettura.
        unsafe { CloseDesktop(d) }.ok();
        letto.ok()?;
        let fine = nome.iter().position(|c| *c == 0).unwrap_or(nome.len());
        Some(String::from_utf16_lossy(&nome[..fine]))
    }

    /// `LogonUI.exe` gira nella sessione `sid`; `None` se i processi non si
    /// leggono.
    fn logon_ui(sid: u32) -> Option<bool> {
        let foto = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }.ok()?;
        let mut voce = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut trovato = Some(false);
        if unsafe { Process32FirstW(foto, &mut voce) }.is_err() {
            trovato = None;
        } else {
            loop {
                let fine = voce
                    .szExeFile
                    .iter()
                    .position(|c| *c == 0)
                    .unwrap_or(voce.szExeFile.len());
                let nome = String::from_utf16_lossy(&voce.szExeFile[..fine]);
                if nome.eq_ignore_ascii_case("logonui.exe") {
                    match sessione_di(voce.th32ProcessID) {
                        Some(s) if s == sid => {
                            trovato = Some(true);
                            break;
                        }
                        Some(_) => {}
                        // Un LogonUI di cui non si legge la sessione: nel dubbio, nella nostra.
                        None => {
                            trovato = None;
                            break;
                        }
                    }
                }
                if unsafe { Process32NextW(foto, &mut voce) }.is_err() {
                    break;
                }
            }
        }
        unsafe { CloseHandle(foto) }.ok();
        trovato
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn libero() -> Lettura {
        Lettura {
            sessione: Some(1),
            utente: Some("mario".into()),
            sessione_bloccata: Some(false),
            desktop: Some("Default".into()),
            logon_ui: Some(false),
        }
    }

    #[test]
    fn libero_solo_con_tutto_letto_e_libero() {
        assert!(!bloccato(&libero()));
        // Ogni parte illeggibile, da sola, vale bloccato.
        for illeggibile in [
            Lettura {
                sessione: None,
                ..libero()
            },
            Lettura {
                utente: None,
                ..libero()
            },
            Lettura {
                sessione_bloccata: None,
                ..libero()
            },
            Lettura {
                desktop: None,
                ..libero()
            },
            Lettura {
                logon_ui: None,
                ..libero()
            },
            Lettura::default(),
        ] {
            assert!(bloccato(&illeggibile), "{illeggibile:?}");
        }
        // E ogni stato di blocco.
        for bloccata in [
            Lettura {
                utente: Some(String::new()),
                ..libero()
            },
            Lettura {
                utente: Some("SYSTEM".into()),
                ..libero()
            },
            Lettura {
                utente: Some("system".into()),
                ..libero()
            },
            Lettura {
                sessione_bloccata: Some(true),
                ..libero()
            },
            Lettura {
                desktop: Some("Winlogon".into()),
                ..libero()
            },
            Lettura {
                desktop: Some("Screen-saver".into()),
                ..libero()
            },
            Lettura {
                logon_ui: Some(true),
                ..libero()
            },
        ] {
            assert!(bloccato(&bloccata), "{bloccata:?}");
        }
        // Il nome del desktop senza badare alle maiuscole, come elementi.
        assert!(!bloccato(&Lettura {
            desktop: Some("default".into()),
            ..libero()
        }));
    }
}
