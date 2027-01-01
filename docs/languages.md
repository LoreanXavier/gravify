# Languages

gravify speaks 23 languages:

| | | | |
| --- | --- | --- | --- |
| English | Čeština | Dansk | Deutsch |
| Español | Français | Magyar | Bahasa Indonesia |
| Italiano | 日本語 | 한국어 | Norsk |
| Nederlands | Polski | Português do Brasil | Română |
| Русский | Svenska | Türkçe | Українська |
| Tiếng Việt | 简体中文 | 繁體中文 | |

A new installation starts in the first language of your system that gravify speaks, otherwise in English. Later you
change it in the settings under "App language", without a restart. An installation that was there before keeps its
language.

**All but English and Turkish were translated by AI, and nobody who speaks them has checked them yet.** Expect
odd sentences. If you find one, please correct it.

There is no Arabic, Hebrew, Persian or Urdu yet. They are written from right to left, and the window would have to be
mirrored for them.

## Correct a line

The texts are in [`crates/gravify-ui/src/words`](../crates/gravify-ui/src/words), one file for each language, such as
`de.tsv` for German. The names of the files are the codes `cs`, `da`, `de`, `es`, `fr`, `hu`, `id`, `it`, `ja`, `ko`,
`nb`, `nl`, `pl`, `pt-BR`, `ro`, `ru`, `sv`, `uk`, `vi`, `zh-CN` and `zh-TW`. Turkish is `turkish.rs`.

Each line has the English text, a tab and the translation. Change only what is after the tab, then open a pull request.
You need nothing else installed for that: GitHub can edit the file in the browser. If you would rather not, open an
[issue](https://github.com/LoreanXavier/gravify/issues/new/choose) with the language, the wrong text and the right one.

What the signs in a text mean:

- `{0}`, `{1}` and `{2}` are filled in by gravify, with a name or a number for example. Each one that the English text
  has must be in the translation once. The order is free.
- `\n` starts a new line.
- `|` separates the forms for different numbers in Czech, Polish, Romanian, Russian and Ukrainian: first for 1, then for a
  few, then for many. In Russian: `{0} трек|{0} трека|{0} треков`. Only texts with a number have it.
- Lines with `#` in front are headings.

A text without a line stays English.

## Numbers, dates and times

They follow the [CLDR](https://cldr.unicode.org), version 48, and are in
[`manners.rs`](../crates/gravify-ui/src/words/manners.rs): the names of months and days, the order of a date, 12 or 24
hours, the first day of a week, the marks in numbers, short numbers such as "1.2M" and the forms for numbers. The names of
notes are there too: B major is "H-Dur" in German.

Prices of tickets are in [`prices.rs`](../crates/gravify-ui/src/words/prices.rs): the sign of a currency, and whether it
stands before or after the amount.

## What the tests look at

`cargo test -p gravify-ui words` finds a line without a tab, a text that is there twice, a gap that is missing, a wrong
number of forms and a space too many. It lists the texts that a language lacks and those that gravify no longer has, and
does not fail because of them. Only Turkish must be complete.

## What stays English

The words that Spotify sends, such as the titles of sections, come in the language that gravify asks for. The messages of
the installer are English, and so are the words that extensions of others bring along.
