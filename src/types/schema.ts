export type FieldType = 
  | 'string'
  | 'text'
  | 'richtext'
  | 'integer'
  | 'biginteger'
  | 'float'
  | 'decimal'
  | 'boolean'
  | 'date'
  | 'datetime'
  | 'json'
  | 'media'
  | 'relation'
  | 'component'
  | 'dynamiczone';

export interface AttributeDefinition {
  type: FieldType;
  required?: boolean;
  unique?: boolean;
  default?: any;
  minLength?: number;
  maxLength?: number;
  configurable?: boolean;
  target?: string; // For relations
  component?: string; // For components
  components?: string[]; // For dynamic zones
  multiple?: boolean;
}

export interface ContentTypeSchema {
  uid: string;
  kind: 'collectionType' | 'singleType';
  info: {
    singularName: string;
    pluralName: string;
    displayName: string;
    description?: string;
  };
  options?: {
    draftAndPublish?: boolean;
  };
  pluginOptions?: {
    i18n?: {
      localized?: boolean;
    };
    [key: string]: any;
  };
  attributes: Record<string, AttributeDefinition>;
}

export interface ContentEntry {
  id: string | number;
  documentId?: string;
  locale?: string;
  localizations?: ContentEntry[];
  createdAt: string;
  updatedAt: string;
  publishedAt?: string | null;
  [key: string]: any;
}

export interface Locale {
  id: number;
  name: string;
  code: string;
  isDefault: boolean;
  createdAt?: string;
  updatedAt?: string;
}

export interface IsoLocale {
  name: string;
  code: string;
}
