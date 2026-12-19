#!/usr/bin/env bash
# Records the USB traffic between a Fujifilm camera and a vendor application
# (X RAW Studio running in a virtual machine with the camera passed through) with
# the kernel's usbmon, plus timestamped notes of what was done in the application.
# Black-box observation only: the application itself is never inspected.
#
#   tools/fuji-usb/capture.sh [output-dir]
#
# Needs: wireshark-cli (tshark), sudo for usbmon. The capture holds whatever the
# application sent, including your RAW files: keep it private.
set -euo pipefail
umask 077

here=$(cd -- "$(dirname -- "$0")" && pwd)
command -v tshark >/dev/null || { echo "tshark is missing: sudo pacman -S wireshark-cli" >&2; exit 1; }

line=$(lsusb -d 04cb: | head -n1 || true)
if [[ -z $line ]]; then
    echo "No Fujifilm camera on USB. Set the camera's connection mode to" >&2
    echo "USB RAW CONV./BACKUP RESTORE and connect it." >&2
    exit 1
fi
bus_raw=$(awk '{print $2}' <<<"$line")
dev_raw=$(awk '{print $4}' <<<"$line" | tr -d :)
if [[ ! "$bus_raw" =~ ^[0-9]+$ || ! "$dev_raw" =~ ^[0-9]+$ ]]; then
    echo "Unexpected lsusb bus/device output: $line" >&2
    exit 1
fi
bus=$((10#$bus_raw))
dev=$((10#$dev_raw))
echo "Camera: $line"

out=${1:-"$HOME/omastudio-captures/$(date +%Y%m%d-%H%M%S)"}
if [[ "$out" == -* ]]; then
    echo "Refusing output directory starting with '-': $out (prefix with ./ if intentional)" >&2
    exit 1
fi
while [[ "$out" != "/" && "$out" == */ ]]; do
    out="${out%/}"
done
if [[ "$out" == "/" ]]; then
    echo "Refusing root directory as output path: $out" >&2
    exit 1
fi
if [[ -L "$out" || ( -e "$out" && ! -d "$out" ) ]]; then
    echo "Refusing non-directory or symlink output path: $out" >&2
    exit 1
fi
install -d -m 700 -- "$out"
if [[ -L "$out" || ! -d "$out" ]]; then
    echo "Refusing unsafe output directory: $out" >&2
    exit 1
fi
chmod 700 -- "$out"

for target in "$out/capture.pcapng" "$out/tshark.log" "$out/markers.tsv" "$out/device" "$out/transcript.txt" "$out/data"; do
    if [[ -L "$target" || -e "$target" ]]; then
        echo "Refusing to overwrite existing path or symlink: $target" >&2
        exit 1
    fi
done

markers="$out/markers.tsv"
: >"$markers"

sudo modprobe usbmon
sudo -v
cap=""
capture_running() {
    [[ -n "${cap:-}" ]] || return 1
    case $'\n'"$(jobs -pr)"$'\n' in
        *$'\n'"$cap"$'\n'*) ;;
        *) return 1 ;;
    esac
    kill -0 "$cap" 2>/dev/null || sudo kill -0 -- "$cap" 2>/dev/null
}
stop_capture() {
    if capture_running; then
        sudo kill -INT -- "$cap" 2>/dev/null || true
    fi
    if [[ -n "${cap:-}" ]]; then
        wait "$cap" 2>/dev/null || true
        cap=""
    fi
}
trap stop_capture EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
sudo tshark -q -i "usbmon$bus" -w "$out/capture.pcapng" 2>"$out/tshark.log" &
cap=$!
sleep 2
if ! capture_running; then
    wait "$cap" 2>/dev/null || true
    cap=""
    echo "tshark exited early; check $out/tshark.log" >&2
    exit 1
fi

cat <<MSG

Recording bus $bus (camera address $dev) to $out
Now use the application one step at a time. Before each step, type a short note
of what you are about to do and press Enter, for example:
  connect | open DSCF0001.RAF | film simulation Classic Chrome | grain strong small
  convert | save profile | read C1
An empty line stops the recording.

MSG
while IFS= read -r -p "> " note && [[ -n $note ]]; do
    printf '%s\t%s\n' "$(date +%s.%N)" "$note" >>"$markers"
done

stop_capture
trap - EXIT INT TERM
if [[ -L "$out" || ! -d "$out" ]]; then
    echo "Refusing to chown inside unsafe output directory: $out" >&2
    exit 1
fi
if [[ -L "$out/capture.pcapng" || ! -f "$out/capture.pcapng" ]]; then
    echo "Refusing to chown missing, symlink, or non-regular capture: $out/capture.pcapng" >&2
    exit 1
fi
sudo chown -h -- "$(id -u):$(id -g)" "$out/capture.pcapng"
if [[ -L "$out/device" || -e "$out/device" ]]; then
    echo "Refusing to overwrite existing path or symlink: $out/device" >&2
    exit 1
fi
echo "device=$dev" >"$out/device"

if [[ -L "$out/transcript.txt" || -e "$out/transcript.txt" || -L "$out/data" ]]; then
    echo "Refusing unsafe transcript/data output path under: $out" >&2
    exit 1
fi
python3 -I "$here/decode.py" --device "$dev" --markers "$markers" --dump "$out/data" -- "$out/capture.pcapng" >"$out/transcript.txt"
echo "Transcript: $out/transcript.txt"
