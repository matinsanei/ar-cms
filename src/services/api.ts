import axios from 'axios';
import { ContentTypeSchema, ContentEntry, Locale, IsoLocale } from '../types/schema';

export const api = axios.create({
  baseURL: '',
  headers: {
    'Content-Type': 'application/json',
  },
});

export interface CurrentAdmin {
  id: number;
  username?: string;
  email: string;
  firstname?: string;
  lastname?: string;
}

export const cmsService = {
  // Current admin profile (used for presence/collaboration labels)
  async getCurrentUser(): Promise<CurrentAdmin> {
    const res = await api.get('/admin/users/me');
    return res.data.data;
  },

  // Schema endpoints
  async getSchema(): Promise<{ contentTypes: Record<string, ContentTypeSchema> }> {
    const res = await api.get('/content-type-builder/schema');
    return res.data;
  },

  async updateSchema(data: { contentTypes: ContentTypeSchema[] }): Promise<{ success: boolean }> {
    const res = await api.post('/content-type-builder/update-schema', { data });
    return res.data;
  },

  async createContentType(schema: ContentTypeSchema): Promise<ContentTypeSchema> {
    const res = await api.post('/content-type-builder/content-types', { contentType: schema });
    return res.data.data;
  },

  async deleteContentType(uid: string): Promise<void> {
    await api.delete(`/content-type-builder/content-types/${uid}`);
  },

  // Content entries endpoints
  async getEntries(uid: string, params?: any): Promise<{ data: ContentEntry[]; results?: ContentEntry[]; meta: any; pagination?: any }> {
    const res = await api.get(`/content-manager/collection-types/${uid}`, { params });
    const results = res.data.data || res.data.results || [];
    return {
      data: results,
      results,
      meta: res.data.meta || { pagination: res.data.pagination },
      pagination: res.data.pagination || res.data.meta?.pagination,
    };
  },

  async getEntry(uid: string, id: string | number, params?: any): Promise<{ data: ContentEntry; meta?: any }> {
    const res = await api.get(`/content-manager/collection-types/${uid}/${id}`, { params });
    return res.data;
  },

  async createEntry(uid: string, data: any, params?: any): Promise<{ data: ContentEntry }> {
    const res = await api.post(`/content-manager/collection-types/${uid}`, data, { params });
    return res.data;
  },

  async updateEntry(uid: string, id: string | number, data: any, params?: any): Promise<{ data: ContentEntry }> {
    const res = await api.put(`/content-manager/collection-types/${uid}/${id}`, data, { params });
    return res.data;
  },

  async deleteEntry(uid: string, id: string | number, params?: any): Promise<void> {
    await api.delete(`/content-manager/collection-types/${uid}/${id}`, { params });
  },

  async publishEntry(uid: string, id: string | number, params?: any): Promise<{ data: ContentEntry }> {
    const res = await api.post(`/content-manager/collection-types/${uid}/${id}/actions/publish`, {}, { params });
    return res.data;
  },

  async unpublishEntry(uid: string, id: string | number, params?: any): Promise<{ data: ContentEntry }> {
    const res = await api.post(`/content-manager/collection-types/${uid}/${id}/actions/unpublish`, {}, { params });
    return res.data;
  },

  // Concurrency & Active Presence
  async registerPresence(uid: string, id: string | number, payload: { sessionId: string; userName: string; userEmail: string }): Promise<{ activeEditors: Array<{ sessionId: string; userName: string; userEmail: string; lastSeen: number }> }> {
    const res = await api.post(`/content-manager/collection-types/${uid}/${id}/presence`, payload);
    return res.data.data;
  },

  async getPresence(uid: string, id: string | number): Promise<{ activeEditors: Array<{ sessionId: string; userName: string; userEmail: string; lastSeen: number }> }> {
    const res = await api.get(`/content-manager/collection-types/${uid}/${id}/presence`);
    return res.data.data;
  },

  async leavePresence(uid: string, id: string | number, sessionId: string): Promise<void> {
    await api.delete(`/content-manager/collection-types/${uid}/${id}/presence`, { params: { sessionId } });
  },

  // i18n Locales endpoints
  async getLocales(): Promise<Locale[]> {
    const res = await api.get('/i18n/locales');
    return res.data;
  },

  async getIsoLocales(): Promise<IsoLocale[]> {
    const res = await api.get('/i18n/iso-locales');
    return res.data;
  },

  async createLocale(data: { name: string; code: string; isDefault?: boolean }): Promise<Locale> {
    const res = await api.post('/i18n/locales', data);
    return res.data;
  },

  async updateLocale(id: number, data: { name?: string; isDefault?: boolean }): Promise<Locale> {
    const res = await api.put(`/i18n/locales/${id}`, data);
    return res.data;
  },

  async deleteLocale(id: number): Promise<void> {
    await api.delete(`/i18n/locales/${id}`);
  },
};
