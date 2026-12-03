import { describe, it, expect, beforeAll } from 'vitest';

const BACKEND_URL = 'http://127.0.0.1:8088';

describe('Matin CMS / i18n Internationalization & Multi-Locale Protocol Suite', () => {
  let createdFaLocaleId = 0;
  let createdDeLocaleId = 0;
  let sharedDocumentId = '';
  let enArticleId = 0;
  let faArticleId = 0;

  beforeAll(async () => {
    // Ensure clean state for i18n tests by removing any non-default test locales
    const res = await fetch(`${BACKEND_URL}/i18n/locales`);
    if (res.ok) {
      const list = await res.json();
      for (const loc of list) {
        if (!loc.isDefault && (loc.code === 'fa' || loc.code === 'de' || loc.code === 'test')) {
          await fetch(`${BACKEND_URL}/i18n/locales/${loc.id}`, { method: 'DELETE' });
        }
      }
    }
  });

  // ----------------------------------------------------
  // 1. Locales Management API
  // ----------------------------------------------------
  describe('1. Locales Configuration & ISO Registry', () => {
    it('GET /i18n/iso-locales returns ISO standard languages list including Persian & English', async () => {
      const res = await fetch(`${BACKEND_URL}/i18n/iso-locales`);
      expect(res.status).toBe(200);
      const list = await res.json();
      expect(Array.isArray(list)).toBe(true);
      expect(list.length).toBeGreaterThanOrEqual(5);

      const codes = list.map((l: any) => l.code);
      expect(codes).toContain('en');
      expect(codes).toContain('fa');
      expect(codes).toContain('fr');
      expect(codes).toContain('de');
    });

    it('GET /api/i18n/iso-locales also serves ISO list through public API prefix', async () => {
      const res = await fetch(`${BACKEND_URL}/api/i18n/iso-locales`);
      expect(res.status).toBe(200);
      const list = await res.json();
      expect(list.some((l: any) => l.code === 'fa')).toBe(true);
    });

    it('GET /i18n/locales returns installed locales with default English locale', async () => {
      const res = await fetch(`${BACKEND_URL}/i18n/locales`);
      expect(res.status).toBe(200);
      const locales = await res.json();
      expect(Array.isArray(locales)).toBe(true);
      expect(locales.length).toBeGreaterThanOrEqual(1);

      const defaultLoc = locales.find((l: any) => l.isDefault);
      expect(defaultLoc).toBeDefined();
      expect(defaultLoc.code).toBe('en');
      expect(defaultLoc.name).toContain('English');
    });

    it('POST /i18n/locales installs Persian (fa) locale successfully', async () => {
      const res = await fetch(`${BACKEND_URL}/i18n/locales`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({
          code: 'fa',
          name: 'Persian (fa)',
          isDefault: false,
        }),
      });
      expect(res.status).toBe(201);
      const created = await res.json();
      expect(created).toHaveProperty('id');
      expect(created.code).toBe('fa');
      expect(created.name).toBe('Persian (fa)');
      expect(created.isDefault).toBe(false);
      createdFaLocaleId = created.id;
    });

    it('POST /i18n/locales rejects duplicate locale code with 400 Bad Request', async () => {
      const res = await fetch(`${BACKEND_URL}/i18n/locales`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({
          code: 'fa',
          name: 'Persian Duplicate',
        }),
      });
      expect(res.status).toBe(400);
      const error = await res.json();
      expect(error.error.message).toContain('already exists');
    });

    it('POST /i18n/locales validates required code & name parameters', async () => {
      const res = await fetch(`${BACKEND_URL}/i18n/locales`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({}),
      });
      expect(res.status).toBe(400);
    });

    it('PUT /i18n/locales/:id updates locale name', async () => {
      const res = await fetch(`${BACKEND_URL}/i18n/locales/${createdFaLocaleId}`, {
        method: 'PUT',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({
          name: 'Persian / Farsi (fa)',
        }),
      });
      expect(res.status).toBe(200);
      const updated = await res.json();
      expect(updated.name).toBe('Persian / Farsi (fa)');
    });

    it('DELETE /i18n/locales/:id refuses deletion of default locale with 400 error', async () => {
      const localesRes = await fetch(`${BACKEND_URL}/i18n/locales`);
      const locales = await localesRes.json();
      const defaultLoc = locales.find((l: any) => l.isDefault);

      const res = await fetch(`${BACKEND_URL}/i18n/locales/${defaultLoc.id}`, {
        method: 'DELETE',
      });
      expect(res.status).toBe(400);
      const body = await res.json();
      expect(body.error.message).toContain('Cannot delete the default locale');
    });

    it('installs and subsequently deletes a secondary locale (de)', async () => {
      const createRes = await fetch(`${BACKEND_URL}/i18n/locales`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({
          code: 'de',
          name: 'German (de)',
          isDefault: false,
        }),
      });
      expect(createRes.status).toBe(201);
      const deLoc = await createRes.json();
      createdDeLocaleId = deLoc.id;

      const deleteRes = await fetch(`${BACKEND_URL}/i18n/locales/${createdDeLocaleId}`, {
        method: 'DELETE',
      });
      expect(deleteRes.status).toBe(200);

      // Verify German is gone
      const listRes = await fetch(`${BACKEND_URL}/i18n/locales`);
      const list = await listRes.json();
      expect(list.some((l: any) => l.code === 'de')).toBe(false);
    });

    it('GET /admin/users/me/permissions dynamically includes all installed locales', async () => {
      const res = await fetch(`${BACKEND_URL}/admin/users/me/permissions`);
      expect(res.status).toBe(200);
      const body = await res.json();
      const articlePerm = body.data.find(
        (p: any) => p.action === 'plugin::content-manager.explorer.read' && p.subject === 'api::article.article'
      );
      expect(articlePerm).toBeDefined();
      expect(articlePerm.properties.locales).toContain('en');
      expect(articlePerm.properties.locales).toContain('fa');
    });
  });

  // ----------------------------------------------------
  // 2. Multi-Locale Content Entries & Translations
  // ----------------------------------------------------
  describe('2. Multi-Locale Content Entries & Document Sharing', () => {
    it('creates a base English article (default locale auto-assigned)', async () => {
      const res = await fetch(`${BACKEND_URL}/content-manager/collection-types/api::article.article`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({
          title: 'Next-Gen Cloud Architecture',
          content: 'Modern architectures leverage edge and Rust runtimes.',
        }),
      });
      expect(res.status).toBe(201);
      const body = await res.json();
      expect(body.data).toHaveProperty('documentId');
      expect(body.data.locale).toBe('en');
      expect(body.data.title).toBe('Next-Gen Cloud Architecture');
      sharedDocumentId = body.data.documentId;
      enArticleId = body.data.id;
    });

    it('creates a Persian (fa) translation linked to the same documentId', async () => {
      const res = await fetch(`${BACKEND_URL}/content-manager/collection-types/api::article.article`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({
          documentId: sharedDocumentId,
          locale: 'fa',
          title: 'معماری ابری نسل جدید',
          content: 'معماری‌های مدرن از زمان اجرای اج و راست استفاده می‌کنند.',
        }),
      });
      expect(res.status).toBe(201);
      const body = await res.json();
      expect(body.data.documentId).toBe(sharedDocumentId);
      expect(body.data.locale).toBe('fa');
      expect(body.data.title).toBe('معماری ابری نسل جدید');
      faArticleId = body.data.id;

      // Ensure the Persian and English translations have distinct IDs but share documentId
      expect(faArticleId).not.toBe(enArticleId);
    });

    it('GET /content-manager/collection-types/api::article.article/:docId?locale=fa returns Persian version with English in localizations', async () => {
      const res = await fetch(
        `${BACKEND_URL}/content-manager/collection-types/api::article.article/${sharedDocumentId}?locale=fa`
      );
      expect(res.status).toBe(200);
      const body = await res.json();
      expect(body.data.locale).toBe('fa');
      expect(body.data.title).toBe('معماری ابری نسل جدید');

      // Verify localizations array includes the sibling English version
      expect(Array.isArray(body.data.localizations)).toBe(true);
      expect(body.data.localizations.length).toBeGreaterThanOrEqual(1);
      const enSibling = body.data.localizations.find((l: any) => l.locale === 'en');
      expect(enSibling).toBeDefined();
      expect(enSibling.title).toBe('Next-Gen Cloud Architecture');

      // Verify meta contains availableLocales
      expect(body.meta.availableLocales).toContain('en');
      expect(body.meta.availableLocales).toContain('fa');
    });

    it('GET /content-manager/collection-types/api::article.article/:docId?locale=en returns English version with Persian in localizations', async () => {
      const res = await fetch(
        `${BACKEND_URL}/content-manager/collection-types/api::article.article/${sharedDocumentId}?locale=en`
      );
      expect(res.status).toBe(200);
      const body = await res.json();
      expect(body.data.locale).toBe('en');
      expect(body.data.title).toBe('Next-Gen Cloud Architecture');

      const faSibling = body.data.localizations.find((l: any) => l.locale === 'fa');
      expect(faSibling).toBeDefined();
      expect(faSibling.title).toBe('معماری ابری نسل جدید');
    });

    it('filters collection entries by ?locale=fa returning only Persian documents', async () => {
      const res = await fetch(
        `${BACKEND_URL}/content-manager/collection-types/api::article.article?locale=fa`
      );
      expect(res.status).toBe(200);
      const body = await res.json();
      const results = body.results || body.data;
      expect(Array.isArray(results)).toBe(true);
      expect(results.length).toBeGreaterThanOrEqual(1);
      for (const entry of results) {
        expect(entry.locale).toBe('fa');
      }
    });

    it('filters collection entries by ?locale=en returning only English documents', async () => {
      const res = await fetch(
        `${BACKEND_URL}/content-manager/collection-types/api::article.article?locale=en`
      );
      expect(res.status).toBe(200);
      const body = await res.json();
      const results = body.results || body.data;
      expect(Array.isArray(results)).toBe(true);
      expect(results.length).toBeGreaterThanOrEqual(1);
      for (const entry of results) {
        expect(entry.locale).toBe('en');
      }
    });

    it('queries with ?locale=all returning all locales', async () => {
      const res = await fetch(
        `${BACKEND_URL}/content-manager/collection-types/api::article.article?locale=all`
      );
      expect(res.status).toBe(200);
      const body = await res.json();
      const results = body.results || body.data;
      const localesPresent = results.map((e: any) => e.locale);
      expect(localesPresent).toContain('en');
      expect(localesPresent).toContain('fa');
    });

    it('updates specific localized entry via PUT with locale parameter', async () => {
      const res = await fetch(
        `${BACKEND_URL}/content-manager/collection-types/api::article.article/${sharedDocumentId}?locale=fa`,
        {
          method: 'PUT',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify({
            title: 'معماری ابری نسل جدید (ویرایش شده)',
          }),
        }
      );
      expect(res.status).toBe(200);
      const body = await res.json();
      expect(body.data.title).toBe('معماری ابری نسل جدید (ویرایش شده)');
      expect(body.data.locale).toBe('fa');

      // Verify English version is untouched
      const enRes = await fetch(
        `${BACKEND_URL}/content-manager/collection-types/api::article.article/${sharedDocumentId}?locale=en`
      );
      const enBody = await enRes.json();
      expect(enBody.data.title).toBe('Next-Gen Cloud Architecture');
    });
  });

  // ----------------------------------------------------
  // 3. Public Storefront Content API Localization
  // ----------------------------------------------------
  describe('3. Public Storefront API Localization (/api/articles)', () => {
    beforeAll(async () => {
      // Publish both English and Persian versions
      await fetch(
        `${BACKEND_URL}/content-manager/collection-types/api::article.article/${sharedDocumentId}/actions/publish?locale=en`,
        { method: 'POST' }
      );
      // Also publish via specific id or documentId + locale
      await fetch(
        `${BACKEND_URL}/content-manager/collection-types/api::article.article/${faArticleId}/actions/publish`,
        { method: 'POST' }
      );
    });

    it('GET /api/articles?locale=fa returns published Persian articles', async () => {
      const res = await fetch(`${BACKEND_URL}/api/articles?locale=fa`);
      expect(res.status).toBe(200);
      const body = await res.json();
      expect(Array.isArray(body.data)).toBe(true);
      const faArticles = body.data.filter((a: any) => a.documentId === sharedDocumentId);
      expect(faArticles.length).toBe(1);
      expect(faArticles[0].locale).toBe('fa');
      expect(faArticles[0].title).toContain('معماری');
    });

    it('GET /api/articles?locale=en returns published English articles', async () => {
      const res = await fetch(`${BACKEND_URL}/api/articles?locale=en`);
      expect(res.status).toBe(200);
      const body = await res.json();
      const enArticles = body.data.filter((a: any) => a.documentId === sharedDocumentId);
      expect(enArticles.length).toBe(1);
      expect(enArticles[0].locale).toBe('en');
      expect(enArticles[0].title).toBe('Next-Gen Cloud Architecture');
    });

    it('GET /api/articles?locale=all returns articles in all languages with localizations populated', async () => {
      const res = await fetch(`${BACKEND_URL}/api/articles?locale=all`);
      expect(res.status).toBe(200);
      const body = await res.json();
      const matches = body.data.filter((a: any) => a.documentId === sharedDocumentId);
      expect(matches.length).toBe(2);

      // Verify each has localizations
      for (const m of matches) {
        expect(Array.isArray(m.localizations)).toBe(true);
      }
    });

    it('GET /api/articles/:id?locale=fa returns single localized article', async () => {
      const res = await fetch(`${BACKEND_URL}/api/articles/${sharedDocumentId}?locale=fa`);
      expect(res.status).toBe(200);
      const body = await res.json();
      expect(body.data.locale).toBe('fa');
      expect(body.data.documentId).toBe(sharedDocumentId);
    });
  });
});
