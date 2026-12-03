import { describe, it, expect, beforeAll } from 'vitest';

const BACKEND_URL = 'http://127.0.0.1:8088';

describe('CMS Enterprise / Page Builder, Dynamic Zones, Draft & Publish & Concurrency Suite', () => {
  let createdPageId = 0;
  let createdPageDocId = '';
  let initialUpdatedAt = '';

  beforeAll(async () => {
    // Clean up any test pages
    const res = await fetch(`${BACKEND_URL}/content-manager/collection-types/api::page.page`);
    if (res.ok) {
      const body = await res.json();
      const list = body.data || body.results || [];
      for (const p of list) {
        if (p.slug === 'test-landing-page' || p.slug === 'test-concurrency-page') {
          await fetch(`${BACKEND_URL}/content-manager/collection-types/api::page.page/${p.id}`, { method: 'DELETE' });
        }
      }
    }
  });

  // ----------------------------------------------------
  // 1. Dynamic Zone & Storefront Blocks Layout
  // ----------------------------------------------------
  describe('1. Dynamic Zone & Storefront Block Composition', () => {
    it('creates a landing page with full dynamic zone storefront blocks', async () => {
      const pagePayload = {
        title: 'Spring Tech Expo 2026',
        slug: 'test-landing-page',
        blocks: [
          {
            id: 'hero-1',
            __component: 'blocks.hero-carousel',
            title: 'Welcome to Future of Computing',
            subtitle: 'Empowering enterprise workflows',
            ctaText: 'Explore Now',
            link: '/products',
            imageUrl: '/images/hero-1.webp',
          },
          {
            id: 'marquee-1',
            __component: 'blocks.marquee',
            items: ['⚡ FAST SHIPPING', '🛡️ OFFICIAL WARRANTY', '🎧 24/7 SUPPORT'],
            speed: 'normal',
          },
          {
            id: 'banner-1',
            __component: 'blocks.promotional-banner',
            title: 'Flash 30% Off Everything',
            subtitle: 'Use voucher CODE30',
            button_text: 'Get Voucher',
            button_link: '/deals',
            backgroundColor: '#4f46e5',
          },
          {
            id: 'feat-1',
            __component: 'blocks.featured-products',
            title: 'Top Rated Flagships',
            layout: 'carousel',
            limit: 8,
          },
        ],
      };

      const res = await fetch(`${BACKEND_URL}/content-manager/collection-types/api::page.page`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify(pagePayload),
      });

      expect(res.status).toBe(201);
      const data = await res.json();
      const page = data.data || data;
      expect(page.id).toBeDefined();
      expect(page.documentId).toBeDefined();
      expect(page.slug).toBe('test-landing-page');

      // Verify dynamic zone blocks array
      expect(Array.isArray(page.blocks)).toBe(true);
      expect(page.blocks.length).toBe(4);
      expect(page.blocks[0].__component).toBe('blocks.hero-carousel');
      expect(page.blocks[1].__component).toBe('blocks.marquee');
      expect(page.blocks[2].__component).toBe('blocks.promotional-banner');
      expect(page.blocks[3].__component).toBe('blocks.featured-products');

      // Verify default draft status
      expect(page.publishedAt).toBeNull();
      expect(page.status).toBe('draft');

      createdPageId = page.id;
      createdPageDocId = page.documentId;
      initialUpdatedAt = page.updatedAt;
    });

    it('reorders dynamic zone blocks (simulating drag-and-drop page restructuring)', async () => {
      // Reorder: Promo Banner first, then Hero, then Featured, then Marquee
      const reorderedBlocks = [
        {
          id: 'banner-1',
          __component: 'blocks.promotional-banner',
          title: 'Flash 30% Off Everything',
          subtitle: 'Use voucher CODE30',
        },
        {
          id: 'hero-1',
          __component: 'blocks.hero-carousel',
          title: 'Welcome to Future of Computing',
        },
        {
          id: 'feat-1',
          __component: 'blocks.featured-products',
          title: 'Top Rated Flagships',
        },
      ];

      const res = await fetch(`${BACKEND_URL}/content-manager/collection-types/api::page.page/${createdPageDocId}`, {
        method: 'PUT',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({
          blocks: reorderedBlocks,
        }),
      });

      expect(res.status).toBe(200);
      const data = await res.json();
      const page = data.data || data;
      expect(page.blocks.length).toBe(3);
      expect(page.blocks[0].__component).toBe('blocks.promotional-banner');
      expect(page.blocks[1].__component).toBe('blocks.hero-carousel');
      expect(page.blocks[2].__component).toBe('blocks.featured-products');

      // Refresh initialUpdatedAt
      initialUpdatedAt = page.updatedAt;
    });
  });

  // ----------------------------------------------------
  // 2. Draft & Publish Workflow Protocol
  // ----------------------------------------------------
  describe('2. Draft & Publish Workflow Lifecycle', () => {
    it('publishes a draft entry via POST /actions/publish', async () => {
      const res = await fetch(
        `${BACKEND_URL}/content-manager/collection-types/api::page.page/${createdPageDocId}/actions/publish`,
        { method: 'POST' }
      );

      expect(res.status).toBe(200);
      const data = await res.json();
      const page = data.data || data;

      expect(page.publishedAt).not.toBeNull();
      expect(page.status).toBe('published');
      expect(new Date(page.publishedAt).getTime()).toBeGreaterThan(0);
      initialUpdatedAt = page.updatedAt;
    });

    it('unpublishes an entry back to draft via POST /actions/unpublish', async () => {
      const res = await fetch(
        `${BACKEND_URL}/content-manager/collection-types/api::page.page/${createdPageDocId}/actions/unpublish`,
        { method: 'POST' }
      );

      expect(res.status).toBe(200);
      const data = await res.json();
      const page = data.data || data;

      expect(page.publishedAt).toBeNull();
      expect(page.status).toBe('draft');
      initialUpdatedAt = page.updatedAt;
    });

    it('re-publishes cleanly and checks public storefront API', async () => {
      // Re-publish
      const pubRes = await fetch(
        `${BACKEND_URL}/content-manager/collection-types/api::page.page/${createdPageDocId}/actions/publish`,
        { method: 'POST' }
      );
      expect(pubRes.status).toBe(200);

      // Verify in public storefront API
      const publicRes = await fetch(`${BACKEND_URL}/api/pages?filters[slug][$eq]=test-landing-page`);
      expect(publicRes.status).toBe(200);
      const publicData = await publicRes.json();
      const list = publicData.data || publicData.results || [];
      expect(list.length).toBeGreaterThanOrEqual(1);
      const found = list.find((p: any) => p.slug === 'test-landing-page');
      expect(found).toBeDefined();
      expect(found.publishedAt).not.toBeNull();
      initialUpdatedAt = (await pubRes.json()).data.updatedAt;
    });
  });

  // ----------------------------------------------------
  // 3. Concurrency Protection & Collaborative Presence (همزمانی)
  // ----------------------------------------------------
  describe('3. Concurrency Protection & Real-time Collaboration (همزمانی)', () => {
    it('registers an active editor heartbeat on a document', async () => {
      const res = await fetch(
        `${BACKEND_URL}/content-manager/collection-types/api::page.page/${createdPageDocId}/presence`,
        {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify({
            sessionId: 'sess-alice-123',
            userName: 'Alice (Content Editor)',
            userEmail: 'alice@pixelstack.io',
          }),
        }
      );

      expect(res.status).toBe(200);
      const body = await res.json();
      expect(body.data).toBeDefined();
      expect(Array.isArray(body.data.activeEditors)).toBe(true);

      const alice = body.data.activeEditors.find((e: any) => e.sessionId === 'sess-alice-123');
      expect(alice).toBeDefined();
      expect(alice.userName).toBe('Alice (Content Editor)');
    });

    it('tracks multiple concurrent editors in real-time', async () => {
      // Bob joins
      const res = await fetch(
        `${BACKEND_URL}/content-manager/collection-types/api::page.page/${createdPageDocId}/presence`,
        {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify({
            sessionId: 'sess-bob-456',
            userName: 'Bob (Store Manager)',
            userEmail: 'bob@pixelstack.io',
          }),
        }
      );

      expect(res.status).toBe(200);
      const body = await res.json();
      const editors = body.data.activeEditors;
      expect(editors.length).toBeGreaterThanOrEqual(2);
      expect(editors.some((e: any) => e.sessionId === 'sess-alice-123')).toBe(true);
      expect(editors.some((e: any) => e.sessionId === 'sess-bob-456')).toBe(true);
    });

    it('GET /presence retrieves the list of currently active collaborators', async () => {
      const res = await fetch(
        `${BACKEND_URL}/content-manager/collection-types/api::page.page/${createdPageDocId}/presence`
      );

      expect(res.status).toBe(200);
      const body = await res.json();
      expect(body.data.activeEditors.length).toBeGreaterThanOrEqual(2);
    });

    it('detects a concurrency conflict (HTTP 409) when saving with stale timestamp', async () => {
      // First, simulate another editor saving changes
      const update1 = await fetch(
        `${BACKEND_URL}/content-manager/collection-types/api::page.page/${createdPageDocId}`,
        {
          method: 'PUT',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify({ title: 'Title by Alice' }),
        }
      );
      expect(update1.status).toBe(200);
      const newServerData = await update1.json();
      const newServerUpdatedAt = newServerData.data.updatedAt;

      // Now, simulate Bob trying to save using his stale initialUpdatedAt
      const conflictRes = await fetch(
        `${BACKEND_URL}/content-manager/collection-types/api::page.page/${createdPageDocId}`,
        {
          method: 'PUT',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify({
            title: 'Title by Bob (Conflicting)',
            _expectedUpdatedAt: initialUpdatedAt, // Stale!
          }),
        }
      );

      expect(conflictRes.status).toBe(409);
      const conflictBody = await conflictRes.json();
      expect(conflictBody.error).toBe('ConflictError');
      expect(conflictBody.currentUpdatedAt).toBe(newServerUpdatedAt);
    });

    it('allows force overwrite when user explicitly overrides concurrency conflict', async () => {
      const forceRes = await fetch(
        `${BACKEND_URL}/content-manager/collection-types/api::page.page/${createdPageDocId}`,
        {
          method: 'PUT',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify({
            title: 'Title by Bob (Force Overwrite)',
            _forceOverwrite: true,
          }),
        }
      );

      expect(forceRes.status).toBe(200);
      const updated = await forceRes.json();
      expect(updated.data.title).toBe('Title by Bob (Force Overwrite)');
    });

    it('removes editor presence upon session departure', async () => {
      const res = await fetch(
        `${BACKEND_URL}/content-manager/collection-types/api::page.page/${createdPageDocId}/presence?sessionId=sess-alice-123`,
        { method: 'DELETE' }
      );

      expect(res.status).toBe(200);

      // Verify Alice is removed
      const checkRes = await fetch(
        `${BACKEND_URL}/content-manager/collection-types/api::page.page/${createdPageDocId}/presence`
      );
      const checkBody = await checkRes.json();
      expect(checkBody.data.activeEditors.some((e: any) => e.sessionId === 'sess-alice-123')).toBe(false);
    });
  });
});
