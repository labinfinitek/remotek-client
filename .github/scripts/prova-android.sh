#!/usr/bin/env bash
# Prova di avvio dell'APK sull'emulatore: senza blocco schermo l'app si chiude;
# col PIN chiede lo sblocco, si apre col PIN giusto e si chiude se si rinuncia.
# Uso: prova-android.sh <file.apk>   Risultati in prova/
set -euo pipefail
APP=it.infinitek.remotek
ATT="$APP/com.carriez.flutter_hbb.MainActivity"
mkdir -p prova
trap 'adb logcat -d > prova/logcat.txt; adb exec-out screencap -p > prova/ultima.png || true' EXIT
davanti() { grep -m1 -E 'topResumedActivity|mResumedActivity' <<<"$(adb shell dumpsys activity activities)" || true; }
e_davanti() { grep -qE "$1" <<<"$(davanti)"; }
aspetta() { # aspetta <regex> <cosa>
  for _ in $(seq 1 30); do
    if e_davanti "$1"; then echo "ok      $2"; return 0; fi
    sleep 1
  done
  echo "ERRORE  $2: davanti c'e' $(davanti)"; return 1
}

adb shell cmd connectivity airplane-mode enable
adb install "$1"
adb logcat -c

adb shell am start -n "$ATT"
sleep 10
if e_davanti "$APP"; then echo "ERRORE  aperta senza blocco schermo"; exit 1; fi
echo "ok      senza blocco schermo si chiude"

adb shell locksettings set-pin 1234
adb shell am start -n "$ATT"
aspetta 'ConfirmLock|ConfirmDeviceCredential' "chiede lo sblocco"
adb shell input text 1234
adb shell input keyevent 66
aspetta "$APP" "si apre col PIN"
sleep 15
e_davanti "$APP"
adb exec-out screencap -p > prova/avvio.png
adb shell pidof "$APP"

adb shell am force-stop "$APP"
adb shell am start -n "$ATT"
aspetta 'ConfirmLock|ConfirmDeviceCredential' "richiede lo sblocco al riavvio"
adb shell input keyevent 4
sleep 3
if e_davanti "$APP"; then adb shell input keyevent 4; sleep 3; fi
if e_davanti "$APP"; then echo "ERRORE  aperta senza PIN"; exit 1; fi
echo "ok      se si rinuncia si chiude"

if adb logcat -d | grep -E "FATAL EXCEPTION|Fatal signal"; then echo "ERRORE  arresto anomalo"; exit 1; fi
echo "prova riuscita"
