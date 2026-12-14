/* Optional suggestions from the original Điền nhanh constants. No auto-selection. */
(() => {
  'use strict';
  const clinical = Object.freeze([
    'TuanHoan', 'NoiKhoa', 'HoHap', 'TieuHoa', 'ThanTietNieu', 'NoiTiet',
    'CoXuongKhop', 'ThanKinh', 'TamThan', 'NgoaiKhoa', 'DaLieu',
    'SanKhoa', 'PhuKhoa', 'Mat', 'TMH', 'RHM',
  ]);
  const suggestions = new Map([
    ['Mat_KhongKinh_MP', '10'], ['Mat_KhongKinh_MT', '10'],
    ['Mat_KinhLo_MP', '10'], ['Mat_KinhLo_MT', '10'],
    ['Mat_CoKinh_MP', '10'], ['Mat_CoKinh_MT', '10'],
    ['ThiLuc_KhongKinh', '10'], ['ThiLuc_CoKinh', '10'],
    ['TMH_TaiTrai_NoiThuong', '5'], ['TMH_TaiPhai_NoiThuong', '5'],
    ['TMH_TaiTrai_NoiTham', '0,5'], ['TMH_TaiPhai_NoiTham', '0,5'],
    ['ThiTruong_Ngang', 'Bình thường'], ['ThiTruong_Dung', 'Bình thường'], ['SG_GiaTri', 'Bình thường'],
    ...clinical.flatMap(field => [[`${field}_PhanLoai`, 'Loại I'], [`${field}_KetLuan`, 'Đủ điều kiện sức khỏe']]),
    ...['BC', 'HC', 'Protein', 'Duong', 'Cetonic', 'Bilirubin', 'Urobilinogen'].map(field => [`NuocTieu_${field}`, 'Negative']),
    ['NuocTieu_NiTrit', 'Âm Tính'],
    ...['Amphetamin', 'Marijuana', 'Morphin', 'Codein', 'Heroin'].map(field => [`XN_${field}`, 'Âm Tính']),
  ]);
  const normalize = value => value.normalize('NFC').trim().toLocaleLowerCase('vi');
  globalThis.MedinetQuickFillPresets = Object.freeze({
    suggest(target) {
      const suggestion = target && suggestions.get(target.fieldKey);
      if (!suggestion) return null;
      if (target.kind === 'select') {
        const options = target.options.filter(({label}) => normalize(label) === normalize(suggestion));
        return options.length === 1 ? options[0].value : null;
      }
      return target.kind === 'number' ? suggestion.replace(',', '.') : suggestion;
    },
  });
})();
