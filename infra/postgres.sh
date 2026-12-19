#!/bin/sh
set -eu
if [ "$(id -u)" = 0 ] || [ "$(podman info --format '{{.Host.Security.Rootless}}')" != true ]; then
    echo 'Run as an ordinary user with rootless Podman.' >&2
    exit 1
fi
name=makria-pg
port=${MAKRIA_PG_PORT:-5432}
if podman container exists "$name"; then
    podman start "$name" >&2
else
    podman run -d --name "$name" -p "127.0.0.1:$port:5432" \
        -v makria-pg-data:/var/lib/postgresql/data \
        -e POSTGRES_USER=makria -e POSTGRES_PASSWORD=makria -e POSTGRES_DB=makria \
        docker.io/library/postgres:17-alpine >&2
fi
addr=$(podman port "$name" 5432/tcp)
i=0
until podman exec "$name" pg_isready -q -h 127.0.0.1 -U makria; do
    i=$((i+1))
    if [ "$i" -ge 60 ]; then echo "Check podman logs $name" >&2; exit 1; fi
    sleep 1
done
printf 'DATABASE_URL=postgres://makria:makria@%s/makria\n' "$addr"
