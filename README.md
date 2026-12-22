# SaveHub

Hub *self-hosted* de saves de jogos feito em **Rust (Axum + Tokio)**, **Askama + HTMX** e **PostgreSQL 17** (`tsvector` + `GIN`), empacotado com **Docker Compose** atrás de **Traefik bare-metal** (file provider).

## Funcionalidades do MVP

- Contas com hash `argon2` e sessões revogáveis no PostgreSQL (`HttpOnly`, `SameSite=Lax`, `Secure` configurável).
- Controle de cadastro via `ALLOW_REGISTRATION=true/false`.
- Upload de saves em streaming com UUID no disco, validação de extensão e hash **SHA-256** calculado durante o envio.
- Screenshots (`.png`, `.jpg`, `.webp`) validadas por *magic bytes*, com galeria e capa automática.
- Descrição em **Markdown sanitizado** (`pulldown-cmark` + `ammonia`) ou **texto simples**.
- Busca textual nativa (PostgreSQL FTS `tsvector` + `GIN`), filtros por plataforma e tags (`@>`), ordenação e paginação via HTMX.
- Edição e exclusão restritas ao autor ou `admin` (retorno `403` para outros usuários).
- Download em streaming com contador atômico e headers `Content-Disposition: attachment` e `X-Content-Type-Options: nosniff`.
- Endpoint `/health` verificando app + conexão ao PostgreSQL.

## Subir localmente (desenvolvimento / teste)

```bash
cp .env.example .env
# Ajuste POSTGRES_PASSWORD (e HOST_PORT se 3099 estiver em uso)
docker compose -f docker-compose.yml -f docker-compose.dev.yml up -d --build
```

A aplicação ficará acessível em `http://127.0.0.1:3099`.

## Subir em produção atrás do Traefik bare-metal

O `docker-compose.yml` expõe apenas `127.0.0.1:${HOST_PORT:-3099}:3000` (o PostgreSQL permanece isolado na rede Docker interna `internal`, sem porta no host).

1. Configure o `.env`:

```bash
cp .env.example .env
# Defina uma POSTGRES_PASSWORD forte e confira HOST_PORT=3099, COOKIE_SECURE=true, TRUST_PROXY_HEADERS=true
```

2. Suba a stack:

```bash
docker compose up -d --build
```

3. Crie a rota dinâmica no Traefik bare-metal usando [deploy/traefik-savehub.yml.example](deploy/traefik-savehub.yml.example) como base (por exemplo em `/etc/traefik/dynamic/routes-savehub.yml`), ajustando `Host(...)`, `entryPoints`, `middlewares` e a porta `HOST_PORT`.

> **Dicas:**
> - O Traefik bare-metal com `watch: true` recarrega a rota automaticamente.
> - Se o seu Traefik estiver atrás do Cloudflare Tunnel com TLS terminado na borda, mantenha `entryPoints: [web]` e `COOKIE_SECURE=true`.
> - Evite `rate-global` muito restritivo nesta rota (a galeria pode carregar várias screenshots simultâneas); o app já aplica rate limit próprio em login, cadastro, upload e edição.

## Promover um usuário para admin

```bash
docker exec -it savehub-db psql -U savehub -d savehub \
  -c "UPDATE users SET role = 'admin' WHERE email = 'seu@email.com';"
```

## Variáveis de ambiente

Veja [.env.example](.env.example) para todas as opções (`HOST_PORT`, `DATA_DIR`, `MAX_SAVE_SIZE_MB`, `MAX_IMAGE_SIZE_MB`, `MAX_IMAGES_PER_SAVE`, `SESSION_TTL_DAYS`, `ALLOW_REGISTRATION`, `COOKIE_SECURE`, `TRUST_PROXY_HEADERS`).
