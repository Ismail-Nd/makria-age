#!/bin/sh
# Linux integration check. Requires a running Studio on 8181, OpenSSH and Python 3.
# Only temporary keys and a loopback-only, forwarding-only SSH server are used.
set -eu
cd "$(dirname "$0")/../desktop"
d=$(mktemp -d "$HOME/.age-tunnel-check.XXXXXXXX")
trap 'if [ -n "${daemon:-}" ]; then kill "$daemon" 2>/dev/null || true; fi; rm -rf "$d"' EXIT
mkdir -p "$d/desktop/target/debug" "$d/bin"
cp start.sh "$d/desktop/"
cd "$d"
ports=$(python3 -c 'import socket; a,b=socket.socket(),socket.socket(); a.bind(("127.0.0.1",0));b.bind(("127.0.0.1",0));print(a.getsockname()[1],b.getsockname()[1])')
set -- $ports
ssh-keygen -q -t ed25519 -N '' -f host
ssh-keygen -q -t ed25519 -N '' -f client
cat > sshd.conf <<CONFIG
ListenAddress 127.0.0.1
Port $1
HostKey $d/host
AuthorizedKeysFile $d/client.pub
PidFile $d/pid
PasswordAuthentication no
KbdInteractiveAuthentication no
AuthenticationMethods publickey
AllowUsers $(id -un)
AllowTcpForwarding local
PermitOpen 127.0.0.1:8181
MaxSessions 0
CONFIG
echo "[127.0.0.1]:$1 $(cat host.pub)" > known
cat > client.conf <<CONFIG
Host test-hub
 Hostname 127.0.0.1
 Port $1
 IdentitiesOnly yes
 IdentityFile $d/client
 UserKnownHostsFile $d/known
CONFIG
printf '#!/bin/sh\nexec /usr/bin/ssh -F "%s/client.conf" "$@"\n' "$d" > bin/ssh
cat > desktop/target/debug/makria-age <<'STUB'
#!/bin/sh
curl -fsS --noproxy '*' "http://127.0.0.1:$MAKRIA_DESKTOP_PORT/api/v1/ready"
STUB
chmod +x bin/ssh desktop/target/debug/makria-age
/usr/bin/sshd -D -e -f "$d/sshd.conf" >sshd.log 2>&1 &
daemon=$!
sleep 0.5
PATH="$d/bin:$PATH" MAKRIA_DESKTOP_PORT="$2" AGE_STUDIO_SSH=test-hub sh desktop/start.sh || { tail -6 sshd.log; exit 1; }
if curl -fs --max-time 1 "http://127.0.0.1:$2/api/v1/ready"; then exit 1; fi
echo ' Tunnel closed.'
