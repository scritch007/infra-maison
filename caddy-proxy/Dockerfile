FROM caddy:2.11.9-builder AS builder

RUN xcaddy build v2.11.9 \
    --with github.com/caddy-dns/cloudflare@v0.2.4

FROM caddy:2.11.9-alpine

COPY --from=builder /usr/bin/caddy /usr/bin/caddy
COPY Caddyfile /etc/caddy/Caddyfile
COPY internal.caddy /etc/caddy/internal.caddy
COPY legacy-hopto.caddy /etc/caddy/legacy-hopto.caddy
COPY sites.caddy /etc/caddy/sites.caddy
COPY nas-status/ /srv/nas-status/
RUN mkdir -p /var/log/caddy

VOLUME ["/data", "/config"]

EXPOSE 443
