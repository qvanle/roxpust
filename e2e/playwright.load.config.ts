import base from './playwright.config';
import { defineConfig } from '@playwright/test';

// The N.2 load run (make n2): long, run and reported, never part of make e2e.
export default defineConfig({ ...base, testMatch: /load\/.*\.spec\.ts/, reporter: [['list']] });
