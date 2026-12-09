import { defineConfig } from '@playwright/test';

// One folder per AC doc; each test is titled with its AC ID so a failure names the scenario.
// ROX_BASE_PATH picks the build under test: /pma (default) or / for the root build (AC-1.8).
const base = process.env.ROX_BASE_PATH ?? '/pma';
const origin = process.env.ROX_ORIGIN ?? 'http://localhost:8080';

export default defineConfig({
  testDir: '.',
  testMatch: /ac-\d\/.*\.spec\.ts/,
  fullyParallel: false,
  workers: 1,
  retries: 0,
  timeout: 60_000,
  reporter: [['list'], ['html', { open: 'never', outputFolder: 'report' }], ['json', { outputFile: 'report/results.json' }]],
  use: {
    baseURL: origin + (base === '/' ? '' : base) + '/',
    screenshot: 'on',
    trace: 'retain-on-failure',
    launchOptions: {
      ...(process.env.PW_CHROMIUM_EXECUTABLE ? { executablePath: process.env.PW_CHROMIUM_EXECUTABLE } : {}),
      // In CI the browser shares the app's network; keycloak.localhost must reach the keycloak container there
      ...(process.env.PW_HOST_RULES ? { args: [`--host-resolver-rules=${process.env.PW_HOST_RULES}`] } : {}),
    },
  },
  // not inside the HTML report folder: Playwright refuses that
  outputDir: 'test-results',
});
