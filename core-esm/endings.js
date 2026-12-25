// Đuôi tên miền gồm hai phần, như ".com.vn" hay ".co.uk": tên trang web là phần đứng ngay trước nó.
// Dùng chung cho tabs.js và hosts_pure.js.

const SECOND_LEVEL = new Set(['ac', 'ai', 'biz', 'co', 'com', 'edu', 'gov', 'id', 'info', 'io', 'name', 'net', 'org', 'pro']);

/** Các phần của tên miền, đuôi hai phần tính là một: "24h.com.vn" → ["24h", "com.vn"]. */
export function domainParts(domain) {
  const parts = domain.split('.').filter(Boolean);
  const [name, country] = parts.slice(-2);
  if (parts.length > 2 && country.length === 2 && SECOND_LEVEL.has(name)) parts.splice(-2, 2, `${name}.${country}`);
  return parts;
}
