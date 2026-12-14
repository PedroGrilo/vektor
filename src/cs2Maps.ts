/** "de_mirage" -> "Mirage" */
export const mapName = (m: string) => {
  const base = m.replace(/^(de|cs|ar|dz|gd)_/, "").replace(/_/g, " ");
  return base.charAt(0).toUpperCase() + base.slice(1);
};
