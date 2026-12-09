# The E2E runner for CI: Playwright with Chromium, run inside the Compose network next to the app (.woodpecker.yml).
# Build from the repo root: docker build -f e2e/Dockerfile .
FROM mcr.microsoft.com/playwright:v1.65.2-noble
WORKDIR /work
COPY package.json package-lock.json ./
COPY e2e/package.json e2e/
RUN npm ci --workspace e2e --ignore-scripts
COPY e2e e2e
COPY deploy/dev/keycloak deploy/dev/keycloak
ENV PW_HOST_RULES="MAP keycloak.localhost keycloak" KC_URL=http://keycloak:8081
CMD ["npm", "--workspace", "e2e", "run", "test"]
