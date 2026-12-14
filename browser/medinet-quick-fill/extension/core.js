(() => {
  'use strict';

  const origin = 'https://quanlyskcd.medinet.org.vn';
  const routes = Object.freeze([
    ['/nav_group/kskdk_thongtinkham/app/main/dynamicform/viewer/KSKDK_TTHC/', 'mauphieudk', 'admin'],
    ['/nav_group/kskdk_NguoiCaoTuoi/app/main/dynamicform/viewer/KNCT_TTHC/', 'mauphieunct', 'admin'],
    ['/nav_group/kskdk_NguoiCaoTuoi/app/main/dynamicform/viewer/KNCT_PhieuCLS_CanLamSang/', 'mauphieunct', 'lab'],
  ]);
  // Exact business identifiers, not generic search, record identity or login fields.
  const admin = new Map(Object.entries({
    SDT: 'Số điện thoại', DiaChiHienTai: 'Địa chỉ hiện tại',
    DiaChiHienTai_Tinh: 'Tỉnh/thành hiện tại', DiaChiHienTai_XaPhuong: 'Xã/phường hiện tại',
    NoiCongTac: 'Nơi công tác', NoiCongTac_XaPhuong: 'Xã/phường nơi công tác',
    NgheNghiep: 'Nghề nghiệp', NgheNghiepId: 'Nghề nghiệp', NgayBatDauLam: 'Ngày bắt đầu làm',
    TheBHYT: 'Thẻ BHYT', DanTocId: 'Dân tộc', DoiTuongKham: 'Đối tượng khám',
    DiaDiemKham: 'Địa điểm khám', NgayKham: 'Ngày khám', LyDoKham: 'Lý do khám', LyDoKhamSK: 'Lý do khám',
    HinhThucChiTraKhamSK: 'Hình thức chi trả', HinhThucChiTraKhamSK_ChiTiet: 'Hình thức khám',
    NguonKhac_GhiRo: 'Nguồn khác — ghi rõ',
  }));
  const lab = new Map(Object.entries({
    NuocTieu_Protein: 'PRO', NuocTieu_Duong: 'GLU.NT', NuocTieu_Cetonic: 'KET',
    NuocTieu_Bilirubin: 'BIL', NuocTieu_Urobilinogen: 'URO', NuocTieu_NiTrit: 'NIT',
    NuocTieu_HC: 'ERY', NuocTieu_BC: 'LEU', NuocTieu_pH: 'pH', NuocTieu_TiTrong: 'Tỷ trọng nước tiểu',
    SinhHoaMau_ALAT_GPT: 'ALT', SinhHoaMau_ASAT_GOT: 'AST', SinhHoaMau_Creatinin: 'Creatinin',
    SinhHoaMau_DuongMau: 'Đường máu', SinhHoaMau_Ure: 'Urê', CongThucMau_SLTC: 'PLT',
    SLBC_lympho: 'LYM', SLBC_TrungTinh: 'Bạch cầu trung tính', CongThucMau_SLBC: 'WBC',
    XNM_RDW: 'RDW-CV', XNM_MCHC: 'MCHC', XNM_MCH: 'MCH', XNM_MCV: 'MCV',
    XNM_Hematocrit: 'HCT', XNM_HuyetSacTo: 'HGB', XNM_SLHC: 'RBC',
  }));
  const maxText = 1024;
  const maxOptions = 128;
  const blocked = 'button,a,iframe,[role="toolbar"],[role="search"],[role="combobox"],[role="listbox"],[aria-haspopup],[contenteditable="true"],[data-autosave],[autosave],.dx-toolbar,.dx-datagrid,.dx-dropdowneditor,.dx-selectbox,.dx-tagbox,.dx-numberbox,.dx-datebox,.dx-autocomplete,.dx-popup,.dx-overlay-content';
  const opaque = 'dx-select-box,dx-tag-box,dx-number-box,dx-date-box,dx-lookup,dx-autocomplete,dx-drop-down-box,dx-lookup-field,dx-radio-group';
  const constraints = ['type', 'id', 'name', 'data-field', 'inputmode', 'autocomplete', 'min', 'max', 'step', 'minlength', 'maxlength', 'pattern', 'required', 'multiple', 'size', 'value', 'form'];
  const forms = 'input,textarea,select';
  const contextSelector = [
    'cdId', 'recordid', 'phieukhamId', 'MauKham', 'DinhDanhCaNhan', 'KSKDK_DinhDanhCaNhan', 'CCCD', 'CMND',
  ].flatMap(key => [`input[name="${key}" i]`, `input[id="${key}" i]`]).join(',');
  const targets = new WeakMap();
  const plans = new WeakMap();
  const failure = (message) => new Error(message);
  const stale = () => failure('Phiếu hoặc ô đã thay đổi. Hãy chọn lại ô và xem trước.');
  const invalid = () => failure('Giá trị không hợp lệ cho ô đã chọn.');
  const numberId = (value) => /^[1-9][0-9]{0,15}$/.test(value ?? '') && Number.isSafeInteger(Number(value));
  const citizenId = (value) => numberId(value) || /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i.test(value ?? '');

  function page(location) {
    const href = location?.href;
    if (typeof href !== 'string' || href.length > 2048) return null;
    const url = new URL(href);
    if (url.origin !== origin || url.username || url.password || url.hash || href.endsWith('#')) return null;
    const match = routes.find(([path]) => url.pathname.startsWith(path));
    if (!match) return null;
    const [path, sample, group] = match;
    const id = url.pathname.slice(path.length);
    const keys = [...url.searchParams.keys()];
    if (!numberId(id) || keys.length !== 3 || new Set(keys).size !== 3 || !keys.every(key => ['cdId', 'phieukhamId', 'MauKham'].includes(key))) return null;
    const citizen = url.searchParams.get('cdId');
    if (!citizenId(citizen) || url.searchParams.get('phieukhamId') !== id || url.searchParams.get('MauKham') !== sample) return null;
    return {href, id, citizen, sample, group, catalog: group === 'admin' ? admin : lab};
  }

  function supports(location) {
    try {
      if (!page(location)) return false;
      const view = globalThis.document?.defaultView;
      return !view || (view === view.top && view.location.href === location.href);
    } catch { return false; }
  }

  function cleanLabel(value) {
    return typeof value === 'string' ? value.replace(/[\p{C}\s]+/gu, ' ').trim().slice(0, 180) : '';
  }

  function visible(node, view) {
    if (!node.isConnected || node.getRootNode() !== node.ownerDocument || !node.getClientRects().length) return false;
    for (let parent = node; parent; parent = parent.parentElement) {
      if (parent.hidden || parent.inert || parent.getAttribute('aria-hidden') === 'true' || parent.getAttribute('aria-disabled') === 'true') return false;
      const style = view.getComputedStyle(parent);
      if (style.display === 'none' || ['collapse', 'hidden'].includes(style.visibility) || Number(style.opacity) === 0 || style.contentVisibility === 'hidden' || style.pointerEvents === 'none') return false;
    }
    return true;
  }

  function identify(node, context) {
    const {catalog} = context;
    const tag = node.localName;
    const widget = node.closest('dx-text-box,dx-text-area');
    if (widget) {
      // Only the two explicit native text editors observed in the existing entry flow.
      // Do not emulate search or dropdown widgets whose display value is not their value.
      if (context.group !== 'admin' || tag === 'select' || !node.classList.contains('dx-texteditor-input')) return null;
      const wrapper = widget.closest('.DiaChiHienTai,.NguonKhac_GhiRo');
      const keys = ['DiaChiHienTai', 'NguonKhac_GhiRo'].filter(key => wrapper?.classList.contains(key));
      if (keys.length !== 1 || wrapper.querySelectorAll(forms).length !== 1 || wrapper.querySelector(forms) !== node) return null;
      return {key: keys[0], scope: node.closest('form') ?? wrapper, anchor: wrapper, widget};
    }
    const scope = node.closest('form');
    if (!scope || node.form !== scope || scope.closest(blocked) || scope.hasAttribute('data-autosave')) return null;
    const name = node.getAttribute('name');
    const id = node.getAttribute('id');
    const explicit = node.getAttribute('data-field');
    const known = [...new Set([name, id, explicit].filter(key => catalog.has(key)))];
    return known.length === 1 ? {key: known[0], scope, anchor: node, widget: null} : null;
  }

  function selectState(node) {
    if (node.multiple || node.options.length > maxOptions) return null;
    const items = [...node.options].map(option => ({node: option, value: option.value,
      label: cleanLabel(option.label), disabled: option.disabled || option.hidden || !!option.closest('optgroup[disabled],optgroup[hidden]'),
    }));
    const usable = items.filter(option => option.value && !option.disabled);
    if (!usable.length || usable.some(({value, label}) => value.length > maxText || !label || /[\u0000-\u001f\u007f]/.test(value)) || new Set(usable.map(item => item.value)).size !== usable.length) return null;
    // Duplicate current value would make the handoff ambiguous even if one option is disabled.
    if (node.value && items.filter(item => item.value === node.value).length !== 1) return null;
    return {items, usable, selected: node.selectedIndex};
  }

  function markers(scope, context) {
    const nodes = scope.querySelectorAll(contextSelector);
    if (nodes.length > 24) return null;
    const snapshot = [];
    for (const node of nodes) {
      const key = (node.getAttribute('name') ?? node.getAttribute('id') ?? '').toLowerCase();
      const value = node.value;
      const expected = key === 'cdid' ? context.citizen : key === 'phieukhamid' || key === 'recordid' ? context.id : key === 'maukham' ? context.sample : null;
      if (typeof value !== 'string' || value.length > maxText || (expected !== null && value && value !== expected)) return null;
      snapshot.push([node,key,value]);
    }
    return snapshot;
  }

  function inspect(node, location) {
    const context = page(location);
    const doc = node?.ownerDocument;
    const view = doc?.defaultView;
    if (!context || !view || view !== view.top || view.document !== doc || view.location.href !== context.href
      || doc.visibilityState === 'hidden' || (globalThis.document && globalThis.document !== doc) || !node.isConnected) return null;
    const tag = node.localName;
    const Ctor = tag === 'input' ? view.HTMLInputElement : tag === 'textarea' ? view.HTMLTextAreaElement : tag === 'select' ? view.HTMLSelectElement : null;
    if (!Ctor || !(node instanceof Ctor) || node.disabled || node.readOnly || node.matches(':disabled') || node.closest(`${blocked},${opaque}`)
      || node.hasAttribute('onchange') || node.hasAttribute('oninput') || node.hasAttribute('list') || !visible(node, view)) return null;
    const kind = tag === 'input' ? node.type : tag;
    if (!['text', 'tel', 'number', 'date', 'textarea', 'select'].includes(kind)) return null;
    const identified = identify(node, context);
    if (!identified || (identified.widget && !['text','tel','textarea'].includes(kind)) || (identified.widget && node.form && node.form !== identified.scope)) return null;
    if (/(?:^|\s)(username|current-password|new-password|one-time-code|webauthn)(?:\s|$)/i.test(node.autocomplete || '')) return null;
    const valueSetter = Object.getOwnPropertyDescriptor(Ctor.prototype, 'value')?.set;
    const valueGetter = Object.getOwnPropertyDescriptor(Ctor.prototype, 'value')?.get;
    if (!valueSetter || !valueGetter) return null;
    const value = valueGetter.call(node);
    if (typeof value !== 'string' || value.length > maxText || /[\u0000-\u0008\u000b\u000c\u000e-\u001f\u007f]/.test(value)) return null;
    const choice = kind === 'select' ? selectState(node) : null;
    if (kind === 'select' && !choice) return null;
    const contextMarks = markers(identified.scope, context);
    if (!contextMarks) return null;
    const nativeLabels = Array.from(node.labels ?? []).slice(0, 4);
    const label = cleanLabel(nativeLabels.length ? nativeLabels.map(item => item.textContent.slice(0, 180)).join(' ') : node.getAttribute('aria-label')) || context.catalog.get(identified.key);
    if (!label) return null;
    const attributes = constraints.map(key => node.getAttribute(key));
    const formAttributes = ['action','method','id','target'].map(key => identified.scope.getAttribute(key));
    const lineage = [];
    for (let parent = node.parentElement; parent; parent = parent.parentElement) lineage.push(parent);
    const navigationKey = view.navigation?.currentEntry?.key;
    return {...identified, node, doc, view, context, kind, value, choice, contextMarks, label, nativeLabels, attributes, formAttributes, lineage, navigationKey, valueSetter};
  }

  const sameArray = (a, b, equals = (left, right) => left === right) => a.length === b.length && a.every((left, index) => equals(left, b[index]));
  const sameOption = (a, b) => a.node === b.node && a.value === b.value && a.label === b.label && a.disabled === b.disabled;
  function still(original, location, expected = original.value, oldSelection = true) {
    const current = inspect(original.node, location);
    return !!(current && current.doc === original.doc && current.view === original.view && current.context.href === original.context.href
      && current.scope === original.scope && current.anchor === original.anchor && current.widget === original.widget && current.key === original.key
      && current.kind === original.kind && current.value === expected && current.label === original.label
      && current.navigationKey === original.navigationKey && sameArray(current.lineage, original.lineage)
      && sameArray(current.nativeLabels, original.nativeLabels) && sameArray(current.attributes, original.attributes) && sameArray(current.formAttributes, original.formAttributes)
      && sameArray(current.contextMarks, original.contextMarks, sameArray)
      && (!original.choice || (current.choice && sameArray(current.choice.items, original.choice.items, sameOption) && (!oldSelection || original.choice.selected === current.choice.selected))));
  }

  function capture(element, location) {
    try {
      const detail = inspect(element, location);
      if (!detail) return null;
      const options = Object.freeze((detail.choice?.usable ?? []).map(({value, label}) => Object.freeze({value,label})));
      const result = Object.freeze({label: detail.label, value: detail.value, kind: detail.kind, options, fieldKey: detail.key});
      targets.set(result, detail);
      return result;
    } catch { return null; }
  }

  function isCurrent(target, location) {
    try {
      const detail = targets.get(target);
      return !!detail && still(detail, location);
    } catch { return false; }
  }

  function proposed(detail, raw) {
    if (typeof raw !== 'string' || !raw.trim() || raw.length > maxText) throw invalid();
    if (detail.kind === 'select') {
      const chosen = detail.choice.usable.find(option => option.value === raw);
      if (!chosen || detail.choice.items.filter(option => option.value === raw).length !== 1) throw invalid();
      return {value: raw, display: chosen.label};
    }
    const value = detail.kind === 'textarea' ? raw.replace(/\r\n?/g, '\n') : raw;
    if ((detail.kind === 'textarea' ? /[\u0000-\u0008\u000b-\u001f\u007f]/ : /[\u0000-\u001f\u007f]/).test(value)) throw invalid();
    if (detail.kind === 'number' && (!/^-?(?:\d+|\d*\.\d+)$/.test(value) || value.length > 24 || !Number.isFinite(Number(value)))) throw invalid();
    if (detail.kind === 'date' && !/^\d{4}-\d{2}-\d{2}$/.test(value)) throw invalid();
    const node = detail.node;
    if ((node.maxLength >= 0 && value.length > node.maxLength) || (node.minLength >= 0 && value.length < node.minLength)) throw invalid();
    // Validate on an inert detached copy using the same native constraints; no events are emitted.
    const probe = node.cloneNode(false);
    detail.valueSetter.call(probe, value);
    if (probe.value !== value || probe.validity?.valid !== true) throw invalid();
    return {value, display: value};
  }

  function prepare(target, rawValue) {
    const detail = targets.get(target);
    if (!detail || !isCurrent(target, detail.view.location)) throw stale();
    const {value, display} = proposed(detail, rawValue);
    if (value === detail.value) throw failure('Giá trị mới đang giống giá trị hiện tại.');
    const before = detail.choice ? (detail.choice.items[detail.choice.selected]?.label || detail.value) : detail.value;
    const plan = Object.freeze({label: detail.label, before, after: display});
    plans.set(plan, {detail, target, value});
    return plan;
  }

  function apply(plan, location) {
    const item = plans.get(plan);
    plans.delete(plan);
    if (!item || !isCurrent(item.target, location)) throw stale();
    const {detail, value} = item;
    const {node, view} = detail;
    try {
      detail.valueSetter.call(node, value);
      if (!still(detail, location, value, false)) return false;
      node.dispatchEvent(new view.Event('input', {bubbles: true}));
      if (!still(detail, location, value, false)) return false;
      node.dispatchEvent(new view.Event('change', {bubbles: true}));
      return still(detail, location, value, false);
    } catch { return false; }
  }

  globalThis.MedinetQuickFillCore = Object.freeze({supports, capture, isCurrent, prepare, apply});
})();
