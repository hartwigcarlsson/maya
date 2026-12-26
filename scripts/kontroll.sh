#!/bin/bash
# Kör samma kontroller som CI, utom release-bygget, så snabbt som det går utan att störa dem.
#
#   scripts/kontroll.sh              allt
#   scripts/kontroll.sh --utan-webb  utan webbygget och webbläsartesterna
#
# Varje steg skriver en rad med tid och resultat. Hela utdatan ligger i target/kontroll/.
# Felkoden är 0 bara om allt gick igenom.
#
# Ordningen är vald med flit: först byggs allt, sedan körs Rust-testerna parallellt, och sist
# webbläsartesterna ensamma. De har tidsgränser och faller om något annat bygger samtidigt.
cd "$(dirname "$0")/.." || exit 1
webb=1
case ${1:-} in
  '') ;;
  --utan-webb) webb= ;;
  *) echo "okänt val: $1" >&2; exit 2 ;;
esac
logg=target/kontroll
mkdir -p $logg
rm -f $logg/*.log $logg/*.fel

# steg <namn> <kommando ...>
steg() {
  local namn=$1 start=$SECONDS kod antal
  shift
  "$@" > "$logg/$namn.log" 2>&1
  kod=$?
  antal=$(awk '/^test result:/ {g += $4; f += $6; n = 1} /^ℹ (pass|fail) / {if ($2 == "pass") g += $3; else f += $3; n = 1}
    END {if (n) printf "%d godkända, %d fel", g, f}' "$logg/$namn.log")
  if [ $kod = 0 ]; then
    printf 'ok   %-12s %4d s  %s\n' "$namn" $((SECONDS - start)) "$antal"
  else
    touch "$logg/$namn.fel"
    printf 'FEL  %-12s %4d s  %s (felkod %d, %s)\n' "$namn" $((SECONDS - start)) "$antal" $kod "$logg/$namn.log"
    grep -E '^(error|test .*FAILED|✖|Diff in)|panicked at' "$logg/$namn.log" | sort -u | head -20
  fi
  return $kod
}
# Avslutar om ett steg har fallit, eftersom stegen efter bygger på det.
stopp_vid_fel() { ! compgen -G "$logg/*.fel" > /dev/null || exit 1; }

steg fmt cargo fmt --all --check
steg bygg-test cargo test --locked --no-run
stopp_vid_fel

# clippy har en egen katalog, annars väntar den på samma lås som bygget.
[ $webb ] && steg bygg-webb cargo leptos build --cargo-locked &
{
  steg clippy cargo clippy --target-dir target/clippy --locked --all-targets -- -D warnings
  steg clippy-wasm cargo clippy --target-dir target/clippy --locked -p maya-frontend --target wasm32-unknown-unknown -- -D warnings
} &
wait
stopp_vid_fel

# Tillsammans är de tre samma tester som `cargo test`. Inget -p: då byggs andra features.
steg test-enhet cargo test --locked --no-fail-fast --lib --bins &
steg test-server cargo test --locked --no-fail-fast --test '*' &
steg test-doc cargo test --locked --doc &
wait
[ $webb ] && [ ! -e $logg/bygg-webb.fel ] &&
  steg webblasare node --test --test-timeout=120000 'tests/browser/*.test.mjs'
stopp_vid_fel
echo "Allt gick igenom på $SECONDS s."
