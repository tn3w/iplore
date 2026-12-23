FROM caddy:2.11.9-builder@sha256:409a9e515de42fb07fda78ac23b0c37f75d6a039858c399cad3de5c1c97eeeeb AS build
ENV XCADDY_SETCAP=0
WORKDIR /src
COPY . .
RUN xcaddy build \
    --with github.com/tn3w/iplore/integrations/caddy=./caddy \
    --with github.com/tn3w/iplore/integrations=. \
    --output /caddy

FROM caddy:2.11.9@sha256:ba5419d52b77fc3e52d78418342ed27f009d9d36dbae790d12a5dfbbde1b4ab7
COPY --from=build /caddy /usr/bin/caddy
