import { defineConfig } from 'astro/config';
import starlight from '@astrojs/starlight';

export default defineConfig({
  base: process.env.DOCS_BASE || '/',
  integrations: [starlight({
    title: 'codebot',
    locales: {
      root: { label: 'English', lang: 'en' },
      es: { label: 'Español', lang: 'es' },
      zh: { label: '简体中文', lang: 'zh-CN' },
    },
    routeMiddleware: './src/hero-links.ts',
    customCss: ['./src/style.css'],
    sidebar: [
      {
        label: 'Get started',
        translations: { es: 'Primeros pasos', 'zh-CN': '入门' },
        items: ['quickstart', 'skill'],
      },
      {
        label: 'Reference',
        translations: { es: 'Referencia', 'zh-CN': '参考' },
        items: ['languages', 'commands', 'storage'],
      },
      'benchmarks',
    ],
  })],
});
