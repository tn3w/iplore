FROM caddy:2.11.9-builder@sha256:cda07fe9d82728c7ac44d844306d435e98131423dc7b114f05a8a8ecfff94707 AS build
ENV XCADDY_SETCAP=0
WORKDIR /src
COPY . .
RUN xcaddy build \
    --with github.com/tn3w/iplore/integrations/caddy=./caddy \
    --with github.com/tn3w/iplore/integrations=. \
    --output /caddy

FROM caddy:2.11.9@sha256:4851e54a46b206517c574821bb5cc67f170d2156041e9fbc4c9193b45e84a75b
COPY --from=build /caddy /usr/bin/caddy
