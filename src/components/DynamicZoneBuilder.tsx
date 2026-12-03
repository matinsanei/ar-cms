import React, { useState } from 'react';
import {
  GripVertical,
  ChevronDown,
  ChevronUp,
  Plus,
  Trash2,
  Copy,
  Code,
  Sliders,
  Tag,
  ShoppingBag,
  Sparkles,
  Flame,
  LayoutGrid,
  Radio,
  Image as ImageIcon,
  ExternalLink,
  Search,
  Eye,
  X,
  Layers,
  ArrowUp,
  ArrowDown
} from 'lucide-react';

export interface DynamicBlock {
  id?: string | number;
  __component: string;
  [key: string]: any;
}

interface DynamicZoneBuilderProps {
  fieldName: string;
  blocks: DynamicBlock[];
  onChange: (newBlocks: DynamicBlock[]) => void;
  allowedComponents?: string[];
}

interface ComponentMeta {
  slug: string;
  name: string;
  category: 'hero' | 'products' | 'showcase' | 'interactive';
  description: string;
  icon: React.ReactNode;
  defaultData: Record<string, any>;
}

const AVAILABLE_COMPONENTS: ComponentMeta[] = [
  {
    slug: 'blocks.hero-carousel',
    name: 'Hero Carousel Slider',
    category: 'hero',
    description: 'Dynamic full-width hero slider with headline, subtitle, CTA button and slides',
    icon: <Sliders className="w-4 h-4 text-indigo-500" />,
    defaultData: {
      title: 'Next Generation Storefront',
      subtitle: 'Discover ultra premium products crafted for professionals',
      ctaText: 'Shop New Arrivals',
      link: '/products',
      imageUrl: '/images/hero-1.webp',
      layout: 'carousel',
      autoplay: true,
    },
  },
  {
    slug: 'blocks.hero-grid',
    name: 'Hero Grid Banner',
    category: 'hero',
    description: 'Modern split-grid hero presentation for featured collections',
    icon: <LayoutGrid className="w-4 h-4 text-indigo-500" />,
    defaultData: {
      title: 'Elevate Your Digital Life',
      subtitle: 'Exclusive flagship technology collections',
      ctaText: 'Explore Grid',
      link: '/explore',
      imageUrl: '/images/hero-grid.webp',
    },
  },
  {
    slug: 'blocks.promotional-banner',
    name: 'Promotional Banner',
    category: 'hero',
    description: 'High-contrast promotional callout banner with coupon or discount code',
    icon: <Tag className="w-4 h-4 text-amber-500" />,
    defaultData: {
      title: 'Special Season Offer — 25% OFF',
      subtitle: 'Use coupon code WINTER25 at checkout',
      button_text: 'Claim Offer',
      button_link: '/deals',
      backgroundColor: '#312e81',
    },
  },
  {
    slug: 'blocks.featured-products',
    name: 'Featured Products',
    category: 'products',
    description: 'Curated products carousel or grid with dynamic price and rating badges',
    icon: <ShoppingBag className="w-4 h-4 text-emerald-500" />,
    defaultData: {
      title: 'Featured Products',
      subtitle: 'Top rated and verified by customers',
      layout: 'carousel',
      limit: 8,
      showRatings: true,
    },
  },
  {
    slug: 'blocks.new-products',
    name: 'New Arrivals',
    category: 'products',
    description: 'Showcase the latest additions to your catalog with release badges',
    icon: <Sparkles className="w-4 h-4 text-emerald-500" />,
    defaultData: {
      title: 'New Arrivals',
      subtitle: 'Just landed in stock this week',
      limit: 6,
    },
  },
  {
    slug: 'blocks.hot-deals',
    name: 'Hot Flash Deals',
    category: 'products',
    description: 'Time-sensitive flash sales with real-time countdown timer',
    icon: <Flame className="w-4 h-4 text-rose-500" />,
    defaultData: {
      title: 'Flash Sale Deals',
      subtitle: 'Hurry! Limited stock before the timer ends',
      countdownEnd: '2026-12-31T23:59:59Z',
      badge: 'Up to 50% OFF',
    },
  },
  {
    slug: 'blocks.daily-deal',
    name: 'Daily Deal Spotlight',
    category: 'products',
    description: 'Single highlighted product deal of the day',
    icon: <Flame className="w-4 h-4 text-rose-500" />,
    defaultData: {
      title: 'Deal of the Day',
      rank_text: '#1 Best Value Today',
      discount: '40% OFF',
      link: '/deals/today',
    },
  },
  {
    slug: 'blocks.category-showcase',
    name: 'Category Showcase Cards',
    category: 'showcase',
    description: 'Visual cards to navigate primary storefront categories',
    icon: <LayoutGrid className="w-4 h-4 text-sky-500" />,
    defaultData: {
      title: 'Popular Categories',
      subtitle: 'Browse collections curated for every need',
      layout: 'grid',
    },
  },
  {
    slug: 'blocks.categories',
    name: 'Categories Carousel Grid',
    category: 'showcase',
    description: 'Horizontal category chips with icons and direct routing',
    icon: <LayoutGrid className="w-4 h-4 text-sky-500" />,
    defaultData: {
      title: 'Shop by Department',
      layout: 'carousel',
    },
  },
  {
    slug: 'blocks.brand-slider',
    name: 'Brand Logos Slider',
    category: 'showcase',
    description: 'Infinite logo carousel highlighting partner and featured brands',
    icon: <Layers className="w-4 h-4 text-sky-500" />,
    defaultData: {
      title: 'Authorized Official Partners',
      brands: 'Apple, Sony, Samsung, Bose, Asus, Logitech',
    },
  },
  {
    slug: 'blocks.card-showcase',
    name: 'Card Showcase Grid',
    category: 'showcase',
    description: 'Multi-column promotional cards with background art and custom tags',
    icon: <LayoutGrid className="w-4 h-4 text-sky-500" />,
    defaultData: {
      title: 'Curated Collections',
      subtitle: 'Explore specialized hardware and accessories',
    },
  },
  {
    slug: 'blocks.marquee',
    name: 'Animated Marquee Ticker',
    category: 'interactive',
    description: 'Smooth scrolling ticker ribbon for announcements and trust markers',
    icon: <Radio className="w-4 h-4 text-violet-500" />,
    defaultData: {
      title: 'Announcements',
      items: '⚡ Free Express Shipping Over $100 • 🛡️ 2-Year Official Warranty • 🔄 30-Day Money-Back Guarantee • 🎧 24/7 Priority Support',
      speed: 'normal',
      pauseOnHover: true,
    },
  },
  {
    slug: 'product-listing.searchbar',
    name: 'Search Hero Bar',
    category: 'interactive',
    description: 'Prominent search bar with suggested quick query tags',
    icon: <Search className="w-4 h-4 text-violet-500" />,
    defaultData: {
      title: 'Search our entire catalog',
      placeholder: 'Search headphones, monitors, mechanical keyboards...',
      suggested: 'OLED Monitors, Wireless Mice, Mechanical Keyboards, USB-C Hubs',
    },
  },
  {
    slug: 'mock-blocks.image-features',
    name: 'Feature Highlights',
    category: 'interactive',
    description: 'Value propositions with icons and benefit descriptions',
    icon: <Sparkles className="w-4 h-4 text-violet-500" />,
    defaultData: {
      title: 'Why Buy From Us',
      subtitle: 'Enterprise quality and service standards',
    },
  },
  {
    slug: 'blocks.artemis-block',
    name: 'Artemis AI Dynamic Slot',
    category: 'interactive',
    description: 'Personalized AI component slot enriched dynamically at runtime',
    icon: <Sparkles className="w-4 h-4 text-fuchsia-500" />,
    defaultData: {
      title: 'AI Recommendations',
      slotId: 'artemis-slot-personalized',
      variant: 'smart-recs',
    },
  },
];

export const DynamicZoneBuilder: React.FC<DynamicZoneBuilderProps> = ({
  fieldName,
  blocks = [],
  onChange,
  allowedComponents,
}) => {
  const [expandedIndices, setExpandedIndices] = useState<Record<number, boolean>>({ 0: true });
  const [jsonModeIndices, setJsonModeIndices] = useState<Record<number, boolean>>({});
  const [isAddModalOpen, setIsAddModalOpen] = useState(false);
  const [isPreviewModalOpen, setIsPreviewModalOpen] = useState(false);
  const [componentSearch, setComponentSearch] = useState('');
  const [activeCategory, setActiveCategory] = useState<'all' | 'hero' | 'products' | 'showcase' | 'interactive'>('all');
  const [draggedIndex, setDraggedIndex] = useState<number | null>(null);
  const [dragOverIndex, setDragOverIndex] = useState<number | null>(null);

  const availableList = allowedComponents && allowedComponents.length > 0
    ? AVAILABLE_COMPONENTS.filter((c) => allowedComponents.includes(c.slug))
    : AVAILABLE_COMPONENTS;

  const filteredComponents = availableList.filter((c) => {
    const matchesSearch = c.name.toLowerCase().includes(componentSearch.toLowerCase()) ||
      c.slug.toLowerCase().includes(componentSearch.toLowerCase()) ||
      c.description.toLowerCase().includes(componentSearch.toLowerCase());
    const matchesCategory = activeCategory === 'all' || c.category === activeCategory;
    return matchesSearch && matchesCategory;
  });

  const getComponentMeta = (slug: string) => {
    return AVAILABLE_COMPONENTS.find((c) => c.slug === slug) || {
      slug,
      name: slug.replace('blocks.', '').replace('-', ' ').toUpperCase(),
      category: 'showcase' as const,
      description: 'Custom component block',
      icon: <Layers className="w-4 h-4 text-slate-500" />,
      defaultData: {},
    };
  };

  // Reordering helpers
  const handleMove = (fromIndex: number, toIndex: number) => {
    if (toIndex < 0 || toIndex >= blocks.length) return;
    const next = [...blocks];
    const [moved] = next.splice(fromIndex, 1);
    next.splice(toIndex, 0, moved);
    onChange(next);

    // Re-map expanded state
    const nextExpanded: Record<number, boolean> = {};
    Object.keys(expandedIndices).forEach((k) => {
      const idx = Number(k);
      if (idx === fromIndex) nextExpanded[toIndex] = expandedIndices[idx];
      else if (idx === toIndex) nextExpanded[fromIndex] = expandedIndices[idx];
      else nextExpanded[idx] = expandedIndices[idx];
    });
    setExpandedIndices(nextExpanded);
  };

  // Native HTML5 Drag and Drop Handlers
  const handleDragStart = (e: React.DragEvent, index: number) => {
    setDraggedIndex(index);
    e.dataTransfer.effectAllowed = 'move';
    e.dataTransfer.setData('text/plain', String(index));
  };

  const handleDragOver = (e: React.DragEvent, index: number) => {
    e.preventDefault();
    e.dataTransfer.dropEffect = 'move';
    if (dragOverIndex !== index) {
      setDragOverIndex(index);
    }
  };

  const handleDragLeave = () => {
    setDragOverIndex(null);
  };

  const handleDrop = (e: React.DragEvent, targetIndex: number) => {
    e.preventDefault();
    if (draggedIndex === null || draggedIndex === targetIndex) {
      setDraggedIndex(null);
      setDragOverIndex(null);
      return;
    }
    handleMove(draggedIndex, targetIndex);
    setDraggedIndex(null);
    setDragOverIndex(null);
  };

  // Block Actions
  const handleToggleExpand = (index: number) => {
    setExpandedIndices((prev) => ({ ...prev, [index]: !prev[index] }));
  };

  const handleExpandAll = () => {
    const all: Record<number, boolean> = {};
    blocks.forEach((_, i) => (all[i] = true));
    setExpandedIndices(all);
  };

  const handleCollapseAll = () => {
    setExpandedIndices({});
  };

  const handleAddComponent = (compMeta: ComponentMeta) => {
    const newBlock: DynamicBlock = {
      id: `${compMeta.slug.replace(/[^a-zA-Z0-9]/g, '-')}-${Date.now()}`,
      __component: compMeta.slug,
      ...compMeta.defaultData,
    };
    const next = [...blocks, newBlock];
    onChange(next);
    setExpandedIndices((prev) => ({ ...prev, [next.length - 1]: true }));
    setIsAddModalOpen(false);
  };

  const handleDuplicateBlock = (index: number) => {
    const block = blocks[index];
    const duplicated: DynamicBlock = {
      ...JSON.parse(JSON.stringify(block)),
      id: `${block.__component.replace(/[^a-zA-Z0-9]/g, '-')}-${Date.now()}`,
    };
    const next = [...blocks];
    next.splice(index + 1, 0, duplicated);
    onChange(next);
    setExpandedIndices((prev) => ({ ...prev, [index + 1]: true }));
  };

  const handleDeleteBlock = (index: number) => {
    const next = blocks.filter((_, i) => i !== index);
    onChange(next);
  };

  const handleFieldChange = (index: number, key: string, value: any) => {
    const next = [...blocks];
    next[index] = { ...next[index], [key]: value };
    onChange(next);
  };

  const handleJsonChange = (index: number, jsonStr: string) => {
    try {
      const parsed = JSON.parse(jsonStr);
      const next = [...blocks];
      next[index] = parsed;
      onChange(next);
    } catch {
      // Ignore syntax errors while typing
    }
  };

  return (
    <div className="space-y-4">
      {/* Dynamic Zone Bar */}
      <div className="flex items-center justify-between pb-2 border-b border-[#eaeaef]">
        <div className="flex items-center gap-2">
          <Layers className="w-4 h-4 text-[#4945ff]" />
          <h3 className="text-xs font-bold text-[#32324d] uppercase tracking-wider">
            {fieldName} Dynamic Zone ({blocks.length} {blocks.length === 1 ? 'block' : 'blocks'})
          </h3>
        </div>

        <div className="flex items-center gap-2">
          {blocks.length > 0 && (
            <>
              <button
                type="button"
                onClick={() => setIsPreviewModalOpen(true)}
                className="flex items-center gap-1.5 px-2.5 py-1 text-xs font-medium text-slate-700 bg-slate-100 hover:bg-slate-200 rounded-md transition"
                title="Preview page layout mock"
              >
                <Eye className="w-3.5 h-3.5 text-indigo-600" />
                <span>Visual Layout Preview</span>
              </button>
              <button
                type="button"
                onClick={handleExpandAll}
                className="text-[11px] text-[#666687] hover:text-[#4945ff] font-medium px-2 py-1"
              >
                Expand All
              </button>
              <span className="text-slate-300">|</span>
              <button
                type="button"
                onClick={handleCollapseAll}
                className="text-[11px] text-[#666687] hover:text-[#4945ff] font-medium px-2 py-1"
              >
                Collapse All
              </button>
            </>
          )}

          <button
            type="button"
            onClick={() => setIsAddModalOpen(true)}
            className="flex items-center gap-1.5 px-3 py-1.5 bg-[#4945ff] text-white text-xs font-semibold rounded-lg hover:bg-[#2f27fd] transition shadow-sm"
          >
            <Plus className="w-3.5 h-3.5" />
            <span>Add Block</span>
          </button>
        </div>
      </div>

      {/* Empty State */}
      {blocks.length === 0 && (
        <div className="p-8 border-2 border-dashed border-[#dcdce4] rounded-xl text-center bg-slate-50/50">
          <div className="w-12 h-12 rounded-full bg-indigo-50 border border-indigo-200 text-[#4945ff] flex items-center justify-center mx-auto mb-3">
            <Layers className="w-6 h-6" />
          </div>
          <p className="text-sm font-bold text-[#32324d]">No layout blocks configured yet</p>
          <p className="text-xs text-[#666687] mt-1 max-w-sm mx-auto">
            Build your landing or content page by dragging and dropping storefront components.
          </p>
          <button
            type="button"
            onClick={() => setIsAddModalOpen(true)}
            className="mt-4 inline-flex items-center gap-2 px-4 py-2 bg-[#4945ff] text-white text-xs font-semibold rounded-lg hover:bg-[#2f27fd] transition shadow-sm"
          >
            <Plus className="w-4 h-4" />
            <span>Add First Block to Page</span>
          </button>
        </div>
      )}

      {/* Blocks List with Drag & Drop */}
      <div className="space-y-3">
        {blocks.map((block, index) => {
          const meta = getComponentMeta(block.__component);
          const isExpanded = !!expandedIndices[index];
          const isJsonMode = !!jsonModeIndices[index];
          const isDragging = draggedIndex === index;
          const isOver = dragOverIndex === index;

          return (
            <div
              key={block.id || `${block.__component}-${index}`}
              draggable
              onDragStart={(e) => handleDragStart(e, index)}
              onDragOver={(e) => handleDragOver(e, index)}
              onDragLeave={handleDragLeave}
              onDrop={(e) => handleDrop(e, index)}
              className={`bg-white rounded-xl border transition-all duration-150 shadow-sm ${
                isDragging
                  ? 'opacity-40 border-indigo-400 scale-[0.99]'
                  : isOver
                  ? 'border-indigo-600 border-2 bg-indigo-50/20'
                  : 'border-[#eaeaef] hover:border-[#c0c0cf]'
              }`}
            >
              {/* Block Header */}
              <div className="flex items-center justify-between p-3.5 bg-slate-50/80 rounded-t-xl select-none">
                <div className="flex items-center gap-3">
                  {/* Drag Handle */}
                  <div
                    className="cursor-grab active:cursor-grabbing p-1 text-slate-400 hover:text-slate-700 transition"
                    title="Drag to reorder"
                  >
                    <GripVertical className="w-4 h-4" />
                  </div>

                  {/* Position Badge */}
                  <span className="w-5 h-5 rounded-full bg-slate-200 text-[#4945ff] font-mono text-[10px] font-bold flex items-center justify-center">
                    {index + 1}
                  </span>

                  {/* Icon & Component Label */}
                  <div className="flex items-center gap-2">
                    <div className="p-1.5 rounded-lg bg-white border border-slate-200 shadow-2xs">
                      {meta.icon}
                    </div>
                    <div>
                      <div className="flex items-center gap-2">
                        <span className="text-xs font-bold text-[#32324d]">{meta.name}</span>
                        <span className="text-[10px] font-mono px-2 py-0.5 rounded bg-indigo-50 text-indigo-700 border border-indigo-200">
                          {block.__component}
                        </span>
                      </div>
                      {block.title && (
                        <p className="text-[11px] text-[#666687] truncate max-w-md font-medium mt-0.5">
                          "{block.title}"
                        </p>
                      )}
                    </div>
                  </div>
                </div>

                {/* Actions */}
                <div className="flex items-center gap-1.5">
                  {/* Up / Down Controls */}
                  <button
                    type="button"
                    disabled={index === 0}
                    onClick={() => handleMove(index, index - 1)}
                    className="p-1 text-slate-400 hover:text-slate-700 disabled:opacity-30 disabled:hover:text-slate-400 rounded"
                    title="Move Up"
                  >
                    <ArrowUp className="w-3.5 h-3.5" />
                  </button>
                  <button
                    type="button"
                    disabled={index === blocks.length - 1}
                    onClick={() => handleMove(index, index + 1)}
                    className="p-1 text-slate-400 hover:text-slate-700 disabled:opacity-30 disabled:hover:text-slate-400 rounded"
                    title="Move Down"
                  >
                    <ArrowDown className="w-3.5 h-3.5" />
                  </button>

                  <div className="h-4 w-px bg-slate-200 mx-1" />

                  {/* Toggle JSON / Form */}
                  <button
                    type="button"
                    onClick={() => setJsonModeIndices((prev) => ({ ...prev, [index]: !prev[index] }))}
                    className={`p-1.5 rounded text-xs transition ${
                      isJsonMode ? 'bg-indigo-100 text-indigo-700' : 'text-slate-400 hover:text-slate-700'
                    }`}
                    title={isJsonMode ? 'Switch to Form Fields' : 'Switch to Raw JSON'}
                  >
                    <Code className="w-3.5 h-3.5" />
                  </button>

                  {/* Duplicate */}
                  <button
                    type="button"
                    onClick={() => handleDuplicateBlock(index)}
                    className="p-1.5 text-slate-400 hover:text-[#4945ff] rounded transition"
                    title="Duplicate Block"
                  >
                    <Copy className="w-3.5 h-3.5" />
                  </button>

                  {/* Delete */}
                  <button
                    type="button"
                    onClick={() => handleDeleteBlock(index)}
                    className="p-1.5 text-slate-400 hover:text-rose-600 rounded transition"
                    title="Delete Block"
                  >
                    <Trash2 className="w-3.5 h-3.5" />
                  </button>

                  {/* Expand / Collapse */}
                  <button
                    type="button"
                    onClick={() => handleToggleExpand(index)}
                    className="p-1.5 text-slate-400 hover:text-slate-700 rounded transition"
                    title={isExpanded ? 'Collapse' : 'Expand'}
                  >
                    {isExpanded ? <ChevronUp className="w-4 h-4" /> : <ChevronDown className="w-4 h-4" />}
                  </button>
                </div>
              </div>

              {/* Block Body Editor */}
              {isExpanded && (
                <div className="p-5 border-t border-[#eaeaef] bg-white rounded-b-xl">
                  {isJsonMode ? (
                    <div>
                      <div className="flex items-center justify-between mb-2">
                        <label className="text-xs font-semibold text-[#32324d]">Raw JSON Configuration</label>
                        <span className="text-[10px] text-slate-400 font-mono">Updates live</span>
                      </div>
                      <textarea
                        rows={8}
                        defaultValue={JSON.stringify(block, null, 2)}
                        onChange={(e) => handleJsonChange(index, e.target.value)}
                        className="w-full px-3 py-2 text-xs font-mono bg-slate-900 text-emerald-400 rounded-lg border border-slate-700 focus:outline-none focus:ring-2 focus:ring-[#4945ff]"
                      />
                    </div>
                  ) : (
                    <div className="grid grid-cols-1 md:grid-cols-2 gap-4">
                      {/* Common: Title */}
                      <div className="col-span-2 sm:col-span-1">
                        <label className="block text-xs font-semibold text-[#32324d] mb-1">Headline / Title</label>
                        <input
                          type="text"
                          value={block.title || ''}
                          onChange={(e) => handleFieldChange(index, 'title', e.target.value)}
                          placeholder="e.g. Featured Products..."
                          className="w-full px-3 py-1.5 text-xs border border-[#dcdce4] rounded-lg focus:outline-none focus:ring-2 focus:ring-[#4945ff]"
                        />
                      </div>

                      {/* Common: Subtitle */}
                      <div className="col-span-2 sm:col-span-1">
                        <label className="block text-xs font-semibold text-[#32324d] mb-1">Subtitle</label>
                        <input
                          type="text"
                          value={block.subtitle || ''}
                          onChange={(e) => handleFieldChange(index, 'subtitle', e.target.value)}
                          placeholder="e.g. Hand-picked for you..."
                          className="w-full px-3 py-1.5 text-xs border border-[#dcdce4] rounded-lg focus:outline-none focus:ring-2 focus:ring-[#4945ff]"
                        />
                      </div>

                      {/* CTA button text */}
                      {('ctaText' in block || 'button_text' in block || block.__component.includes('hero') || block.__component.includes('banner')) && (
                        <div>
                          <label className="block text-xs font-semibold text-[#32324d] mb-1">Button Text</label>
                          <input
                            type="text"
                            value={block.ctaText || block.button_text || ''}
                            onChange={(e) => {
                              handleFieldChange(index, 'ctaText', e.target.value);
                              handleFieldChange(index, 'button_text', e.target.value);
                            }}
                            placeholder="e.g. Shop Now..."
                            className="w-full px-3 py-1.5 text-xs border border-[#dcdce4] rounded-lg focus:outline-none focus:ring-2 focus:ring-[#4945ff]"
                          />
                        </div>
                      )}

                      {/* Action Link */}
                      {('link' in block || 'button_link' in block || block.__component.includes('hero') || block.__component.includes('banner')) && (
                        <div>
                          <label className="block text-xs font-semibold text-[#32324d] mb-1">Destination URL / Link</label>
                          <input
                            type="text"
                            value={block.link || block.button_link || ''}
                            onChange={(e) => {
                              handleFieldChange(index, 'link', e.target.value);
                              handleFieldChange(index, 'button_link', e.target.value);
                            }}
                            placeholder="e.g. /products or /deals"
                            className="w-full px-3 py-1.5 text-xs border border-[#dcdce4] rounded-lg focus:outline-none focus:ring-2 focus:ring-[#4945ff]"
                          />
                        </div>
                      )}

                      {/* Image URL */}
                      {('imageUrl' in block || 'image' in block || block.__component.includes('hero') || block.__component.includes('banner')) && (
                        <div className="col-span-2">
                          <label className="block text-xs font-semibold text-[#32324d] mb-1 flex items-center justify-between">
                            <span>Image URL / Asset Path</span>
                            <span className="text-[10px] text-slate-400 font-normal">Supports /images/... or remote https://</span>
                          </label>
                          <div className="flex gap-2">
                            <input
                              type="text"
                              value={block.imageUrl || block.image || ''}
                              onChange={(e) => {
                                handleFieldChange(index, 'imageUrl', e.target.value);
                                handleFieldChange(index, 'image', e.target.value);
                              }}
                              placeholder="/images/hero-1.webp"
                              className="flex-1 px-3 py-1.5 text-xs border border-[#dcdce4] rounded-lg focus:outline-none focus:ring-2 focus:ring-[#4945ff]"
                            />
                            {(block.imageUrl || block.image) && (
                              <div className="w-9 h-9 rounded-lg border border-slate-200 overflow-hidden bg-slate-100 flex-shrink-0 flex items-center justify-center">
                                <img
                                  src={block.imageUrl || block.image}
                                  alt="Preview"
                                  className="w-full h-full object-cover"
                                  onError={(e) => ((e.target as HTMLElement).style.display = 'none')}
                                />
                              </div>
                            )}
                          </div>
                        </div>
                      )}

                      {/* Layout toggle if applicable */}
                      {'layout' in block && (
                        <div>
                          <label className="block text-xs font-semibold text-[#32324d] mb-1">Layout Style</label>
                          <select
                            value={block.layout || 'carousel'}
                            onChange={(e) => handleFieldChange(index, 'layout', e.target.value)}
                            className="w-full px-3 py-1.5 text-xs border border-[#dcdce4] rounded-lg bg-white focus:outline-none focus:ring-2 focus:ring-[#4945ff]"
                          >
                            <option value="carousel">Horizontal Carousel</option>
                            <option value="grid">Responsive Grid</option>
                          </select>
                        </div>
                      )}

                      {/* Items / Marquee / Brands text */}
                      {block.__component === 'blocks.marquee' && (
                        <div className="col-span-2">
                          <label className="block text-xs font-semibold text-[#32324d] mb-1">
                            Marquee Items (separated by • or comma)
                          </label>
                          <textarea
                            rows={2}
                            value={Array.isArray(block.items) ? block.items.join(' • ') : (block.items || '')}
                            onChange={(e) => handleFieldChange(index, 'items', e.target.value)}
                            className="w-full px-3 py-1.5 text-xs border border-[#dcdce4] rounded-lg focus:outline-none focus:ring-2 focus:ring-[#4945ff]"
                          />
                        </div>
                      )}

                      {/* Countdown for flash deals */}
                      {block.__component === 'blocks.hot-deals' && (
                        <div>
                          <label className="block text-xs font-semibold text-[#32324d] mb-1">Countdown End Timestamp</label>
                          <input
                            type="text"
                            value={block.countdownEnd || ''}
                            onChange={(e) => handleFieldChange(index, 'countdownEnd', e.target.value)}
                            placeholder="2026-12-31T23:59:59Z"
                            className="w-full px-3 py-1.5 text-xs border border-[#dcdce4] rounded-lg focus:outline-none focus:ring-2 focus:ring-[#4945ff]"
                          />
                        </div>
                      )}

                      {/* Search suggestions */}
                      {block.__component === 'product-listing.searchbar' && (
                        <div className="col-span-2">
                          <label className="block text-xs font-semibold text-[#32324d] mb-1">Suggested Search Chips</label>
                          <input
                            type="text"
                            value={block.suggested || ''}
                            onChange={(e) => handleFieldChange(index, 'suggested', e.target.value)}
                            placeholder="Headphones, Keyboards, Monitors"
                            className="w-full px-3 py-1.5 text-xs border border-[#dcdce4] rounded-lg focus:outline-none focus:ring-2 focus:ring-[#4945ff]"
                          />
                        </div>
                      )}
                    </div>
                  )}
                </div>
              )}
            </div>
          );
        })}
      </div>

      {/* Component Picker Modal */}
      {isAddModalOpen && (
        <div className="fixed inset-0 z-50 bg-black/50 backdrop-blur-xs flex items-center justify-center p-4">
          <div className="bg-white rounded-2xl border border-[#eaeaef] shadow-2xl w-full max-w-2xl max-h-[85vh] flex flex-col overflow-hidden animate-in fade-in zoom-in-95 duration-150">
            {/* Modal Header */}
            <div className="p-5 border-b border-[#eaeaef] flex items-center justify-between">
              <div>
                <h3 className="text-base font-bold text-[#32324d] flex items-center gap-2">
                  <Plus className="w-5 h-5 text-[#4945ff]" />
                  <span>Add a Component to {fieldName}</span>
                </h3>
                <p className="text-xs text-[#666687] mt-0.5">
                  Select a storefront component block to insert into your page layout.
                </p>
              </div>
              <button
                type="button"
                onClick={() => setIsAddModalOpen(false)}
                className="text-slate-400 hover:text-slate-600 p-1.5 rounded-lg hover:bg-slate-100"
              >
                <X className="w-5 h-5" />
              </button>
            </div>

            {/* Search & Category Filter */}
            <div className="px-5 py-3 border-b border-[#eaeaef] bg-slate-50 flex flex-col sm:flex-row gap-3">
              <div className="relative flex-1">
                <Search className="w-4 h-4 text-slate-400 absolute left-3 top-2.5" />
                <input
                  type="text"
                  value={componentSearch}
                  onChange={(e) => setComponentSearch(e.target.value)}
                  placeholder="Search components (Hero, Banner, Deals, Marquee...)"
                  className="w-full pl-9 pr-3 py-1.5 text-xs border border-[#dcdce4] rounded-lg bg-white focus:outline-none focus:ring-2 focus:ring-[#4945ff]"
                />
              </div>

              <div className="flex items-center gap-1 overflow-x-auto text-xs">
                {(['all', 'hero', 'products', 'showcase', 'interactive'] as const).map((cat) => (
                  <button
                    key={cat}
                    type="button"
                    onClick={() => setActiveCategory(cat)}
                    className={`px-2.5 py-1 rounded-md capitalize font-semibold transition ${
                      activeCategory === cat
                        ? 'bg-[#4945ff] text-white shadow-2xs'
                        : 'text-slate-600 hover:bg-slate-200'
                    }`}
                  >
                    {cat}
                  </button>
                ))}
              </div>
            </div>

            {/* Components Grid */}
            <div className="flex-1 overflow-y-auto p-5 grid grid-cols-1 sm:grid-cols-2 gap-3">
              {filteredComponents.map((comp) => (
                <button
                  key={comp.slug}
                  type="button"
                  onClick={() => handleAddComponent(comp)}
                  className="text-left p-3.5 rounded-xl border border-[#eaeaef] hover:border-[#4945ff] hover:bg-indigo-50/30 transition group flex flex-col justify-between"
                >
                  <div className="flex items-start gap-3">
                    <div className="p-2 rounded-lg bg-indigo-50 group-hover:bg-indigo-100 text-[#4945ff] transition">
                      {comp.icon}
                    </div>
                    <div>
                      <h4 className="text-xs font-bold text-[#32324d] group-hover:text-[#4945ff] transition">
                        {comp.name}
                      </h4>
                      <p className="text-[11px] text-[#666687] mt-0.5 leading-snug">
                        {comp.description}
                      </p>
                    </div>
                  </div>
                  <div className="mt-3 pt-2 border-t border-slate-100 flex items-center justify-between">
                    <span className="text-[10px] font-mono text-slate-400">{comp.slug}</span>
                    <span className="text-[10px] font-bold text-[#4945ff] group-hover:underline">
                      + Add
                    </span>
                  </div>
                </button>
              ))}

              {filteredComponents.length === 0 && (
                <div className="col-span-2 text-center py-8 text-xs text-[#666687]">
                  No components matched your search filter.
                </div>
              )}
            </div>
          </div>
        </div>
      )}

      {/* Live Storefront Visual Preview Modal */}
      {isPreviewModalOpen && (
        <div className="fixed inset-0 z-50 bg-black/60 backdrop-blur-xs flex items-center justify-center p-4">
          <div className="bg-slate-100 rounded-2xl border border-slate-300 shadow-2xl w-full max-w-4xl max-h-[90vh] flex flex-col overflow-hidden">
            {/* Modal Header */}
            <div className="p-4 bg-white border-b border-slate-200 flex items-center justify-between">
              <div className="flex items-center gap-2">
                <Eye className="w-5 h-5 text-[#4945ff]" />
                <div>
                  <h3 className="text-sm font-bold text-slate-800">Storefront Page Flow Preview</h3>
                  <p className="text-[11px] text-slate-500">
                    Schematic view of how blocks are stacked on the storefront
                  </p>
                </div>
              </div>
              <button
                type="button"
                onClick={() => setIsPreviewModalOpen(false)}
                className="text-slate-400 hover:text-slate-600 p-1"
              >
                <X className="w-5 h-5" />
              </button>
            </div>

            {/* Preview Stream */}
            <div className="flex-1 overflow-y-auto p-6 space-y-4">
              {blocks.map((b, idx) => (
                <div
                  key={idx}
                  className="bg-white rounded-xl border border-slate-300 shadow-sm p-4 relative overflow-hidden"
                >
                  <div className="flex items-center justify-between mb-2">
                    <div className="flex items-center gap-2">
                      <span className="w-5 h-5 rounded-full bg-indigo-600 text-white font-mono text-[10px] font-bold flex items-center justify-center">
                        {idx + 1}
                      </span>
                      <span className="text-xs font-bold text-slate-800 uppercase tracking-wider">
                        {b.__component}
                      </span>
                    </div>
                    {b.layout && (
                      <span className="text-[10px] px-2 py-0.5 rounded bg-slate-100 text-slate-600 font-mono">
                        {b.layout}
                      </span>
                    )}
                  </div>

                  {b.title && (
                    <h4 className="text-sm font-semibold text-slate-900 mt-1">{b.title}</h4>
                  )}
                  {b.subtitle && (
                    <p className="text-xs text-slate-500 mt-0.5">{b.subtitle}</p>
                  )}

                  {/* Visual mockup thumbnail */}
                  {(b.imageUrl || b.image) && (
                    <div className="mt-2 h-24 rounded-lg bg-slate-100 border border-slate-200 overflow-hidden flex items-center justify-center">
                      <img
                        src={b.imageUrl || b.image}
                        alt="Preview"
                        className="w-full h-full object-cover"
                        onError={(e) => ((e.target as HTMLElement).style.display = 'none')}
                      />
                    </div>
                  )}

                  {(b.ctaText || b.button_text) && (
                    <div className="mt-3">
                      <span className="inline-block px-3 py-1 bg-indigo-600 text-white text-[11px] font-semibold rounded-md shadow-xs">
                        {b.ctaText || b.button_text}
                      </span>
                    </div>
                  )}
                </div>
              ))}
            </div>
          </div>
        </div>
      )}
    </div>
  );
};
