import io
path = 'crates/minipro-core/src/overlay.rs'
text = io.open(path, encoding='utf-8').read()
old = '''fn split_logic_name(name: &str) -> (&str, &str, &str) {
    let base = name.split('@').next().unwrap_or(name);
    let series_len = base
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .count();'''
new = '''fn split_logic_name(name: &str) -> (&str, &str, &str) {
    let base = name.split('@').next().unwrap_or(name);
    // Series prefixes are two digits across the logic naming families this
    // corpus contains (74/54xx, 40/45xx, 82Sxx). Consuming every leading
    // digit would swallow the function number of familyless names — `7400`
    // must parse as 74//00, not series `7400` with no function at all.
    let series_len = base
        .chars()
        .take(2)
        .take_while(|c| c.is_ascii_digit())
        .count();'''
assert text.count(old) == 1
io.open(path, 'w', encoding='utf-8', newline='').write(text.replace(old, new))
print("parse fixed")
