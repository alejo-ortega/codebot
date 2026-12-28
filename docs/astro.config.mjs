import { defineConfig } from 'astro/config';
import starlight from '@astrojs/starlight';
import markdown from './src/markdown.ts';

export default defineConfig({
  site: 'https://codebot.alejo-ortega.xyz',
  base: process.env.DOCS_BASE || '/',
  integrations: [starlight({
    title: 'codebot',
    editLink: { baseUrl: 'https://github.com/alejo-ortega/codebot/edit/main/docs/' },
    components: {
      Footer: './src/Footer.astro',
      PageTitle: './src/PageTitle.astro',
    },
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
      'compare',
      'benchmarks',
    ],
  }), markdown()],
});
