#!/bin/sh
# A fake networksetup for the whole-app tests, the same script as
# src-tauri/src/automatic_proxy/fake_networksetup.rs: it keeps the proxy settings of made-up
# network services in files in STATE and prints what macOS's networksetup prints. `services`
# lists them, a disabled one starting with `*`. Each change is appended to `changes`.
state='STATE'
key() { printf '%s' "$1" | od -An -tx1 | tr -d ' \n'; }
value() { f="$state/$1-$(key "$2")"; if [ -f "$f" ]; then cat "$f"; else printf '%s' "$3"; fi; }
put() { f="$state/$1-$(key "$2")"; printf '%s' "$3" > "$f.tmp"; mv "$f.tmp" "$f"; }
known() { grep -qxF -e "$1" -e "*$1" "$state/services"; }
invalid() { echo '** Error: The parameters were not valid.'; exit 4; }
case "$1" in
  -listallnetworkservices)
    echo 'An asterisk (*) denotes that a network service is disabled.'
    cat "$state/services" ;;
  -getautoproxyurl)
    known "$2" || invalid
    echo "URL: $(value url "$2" '(null)')"
    echo "Enabled: $(value auto "$2" No)" ;;
  -getproxyautodiscovery)
    known "$2" || invalid
    echo "Auto Proxy Discovery: $(value discovery "$2" Off)" ;;
  -getwebproxy|-getsecurewebproxy|-getsocksfirewallproxy)
    known "$2" || invalid
    echo "Enabled: $(value "${1#-get}" "$2" No)"
    echo 'Server: '
    echo 'Port: 0'
    echo 'Authenticated Proxy Enabled: 0' ;;
  -setautoproxyurl|-setautoproxystate)
    printf '%s %s %s\n' "$1" "$2" "$3" >> "$state/changes"
    known "$2" || invalid
    if [ "$1" = -setautoproxyurl ]; then
      [ -n "$3" ] || invalid
      put url "$2" "$3"
      put auto "$2" Yes
    else
      case "$3" in
        on) put auto "$2" Yes ;;
        off) put auto "$2" No ;;
        *) invalid ;;
      esac
    fi ;;
  *) invalid ;;
esac
