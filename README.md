# SaveHub

Hub *self-hosted* de saves de jogos feito em **Rust (Axum + Tokio)**, **Askama + HTMX** e **PostgreSQL 17** (`tsvector` + `GIN`), empacotado com **Docker Compose** atrás do **Traefik**.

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
# Ajuste POSTGRES_PASSWORD no .env
docker compose -f docker-compose.yml -f docker-compose.dev.yml up -d --build
```

A aplicação ficará acessível em `http://127.0.0.1:3088`.

## Subir em produção atrás do Traefik

1. Descubra os parâmetros atuais do seu Traefik:

```bash
docker network ls
docker inspect <container-do-traefik> --format '{{json .Args}}'
```

2. Preencha no `.env`:

```env
POSTGRES_PASSWORD=SENHA_FORTE_E_UNICA
TRAEFIK_NETWORK=<nome-da-rede-do-traefik>
DOMAIN=saves.seu-dominio.com
TRAEFIK_ENTRYPOINT=websecure
TRAEFIK_CERTRESOLVER=<nome-do-resolver>
COOKIE_SECURE=true
TRUST_PROXY_HEADERS=true
```

3. Suba a stack:

```bash
docker compose up -d --build
```

> **Dica:** se seu Traefik tiver middleware global de limite de corpo de requisição menor que `MAX_SAVE_SIZE_MB`, aumente o limite no Traefik para permitir saves grandes.

## Promover um usuário para admin

```bash
docker exec -it savehub-db psql -U savehub -d savehub \
  -c "UPDATE users SET role = 'admin' WHERE email = 'seu@email.com';"
```

## Variáveis de ambiente

Veja [.env.example](.env.example) para todas as opções (`DATA_DIR`, `MAX_SAVE_SIZE_MB`, `MAX_IMAGE_SIZE_MB`, `MAX_IMAGES_PER_SAVE`, `SESSION_TTL_DAYS`, `ALLOW_REGISTRATION`, etc.).
