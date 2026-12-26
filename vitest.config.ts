/** Vitest configuration for Node logic tests and happy-dom React component tests. */
import { defineConfig } from 'vitest/config';

export default defineConfig({
  esbuild: {
    jsx: 'automatic',
  },
  test: {
    environment: 'node',
    include: ['tests/**/*.test.{mjs,ts,tsx}'],
  },
});
