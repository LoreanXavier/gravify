//! How each language writes an amount of money, from CLDR 48.

use super::{language, manner, thousands};
use gravify_model::concerts::Price;
use gravify_state::settings::Language;

/// Currencies that have a sign in the language, with `|` between them. All others are written with their code.
#[rustfmt::skip]
const fn signs(language: Language) -> &'static str {
    match language {
        Language::English => "AUD:A$|BRL:R$|CAD:CA$|CNY:CN¥|EUR:€|GBP:£|HKD:HK$|ILS:₪|INR:₹|JPY:¥|KRW:₩|MXN:MX$|NZD:NZ$|PHP:₱|TWD:NT$|USD:$|VND:₫|XAF:FCFA|XCD:EC$|XCG:Cg.|XOF:F\u{202f}CFA|XPF:CFPF",
        Language::Turkish => "AUD:AU$|BRL:R$|CAD:CA$|CNY:CN¥|EUR:€|GBP:£|HKD:HK$|ILS:₪|INR:₹|JPY:¥|KRW:₩|MXN:MX$|NZD:NZ$|THB:฿|TRY:₺|TWD:NT$|USD:$|VND:₫|XAF:FCFA|XCD:EC$|XCG:Cg.|XOF:F\u{202f}CFA|XPF:CFPF",
        Language::Czech => "AUD:AU$|BRL:R$|CAD:CA$|CNY:CN¥|CZK:Kč|EUR:€|GBP:£|HKD:HK$|JPY:JP¥|KRW:₩|MXN:MX$|NZD:NZ$|TWD:NT$|USD:US$|XAF:FCFA|XCD:EC$|XCG:Cg.|XOF:F\u{202f}CFA|XPF:CFPF",
        Language::Danish => "AUD:AU$|BRL:R$|CAD:CA$|CNY:CN¥|DKK:kr.|EUR:€|GBP:£|HKD:HK$|ILS:₪|INR:₹|JPY:JP¥|KRW:₩|MXN:MX$|NZD:NZ$|THB:฿|TWD:NT$|USD:US$|VND:₫|XAF:FCFA|XCD:EC$|XCG:Cg.|XOF:F\u{202f}CFA|XPF:CFPF",
        Language::German => "AUD:AU$|BRL:R$|CAD:CA$|CNY:CN¥|EUR:€|GBP:£|HKD:HK$|ILS:₪|INR:₹|JPY:¥|KRW:₩|MXN:MX$|NZD:NZ$|THB:฿|TWD:NT$|USD:$|VND:₫|XAF:FCFA|XCD:EC$|XCG:Cg.|XOF:F\u{202f}CFA|XPF:CFPF",
        Language::Spanish => "EUR:€|THB:฿|USD:US$|VND:₫|XCG:Cg.|XPF:CFPF",
        Language::French => "ARS:$AR|AUD:$AU|BMD:$BM|BND:$BN|BRL:R$|BZD:$BZ|CAD:$CA|CLP:$CL|COP:$CO|EUR:€|FJD:$FJ|FKP:£FK|GBP:£GB|GIP:£GI|ILS:₪|INR:₹|KRW:₩|LBP:£LB|MXN:$MX|NAD:$NA|NZD:$NZ|SBD:$SB|SGD:$SG|SRD:$SR|TTD:$TT|USD:$US|UYU:$UY|VND:₫|WST:$WS|XAF:FCFA|XCG:Cg.|XOF:F\u{202f}CFA|XPF:FCFP",
        Language::Hungarian => "HUF:Ft|JPY:¥|XAF:FCFA|XCG:Cg.|XOF:F\u{202f}CFA|XPF:CFPF",
        Language::Indonesian => "AUD:AU$|BRL:R$|CAD:CA$|CNY:CN¥|EUR:€|GBP:£|HKD:HK$|IDR:Rp|ILS:₪|INR:Rs|JPY:JP¥|KRW:₩|MXN:MX$|NZD:NZ$|THB:฿|TWD:NT$|USD:US$|VND:₫|XAF:FCFA|XCD:EC$|XCG:Cg.|XOF:F\u{202f}CFA|XPF:CFPF",
        Language::Italian => "AUD:A$|CAD:CA$|CNY:CN¥|EUR:€|GBP:£|ILS:₪|NZD:NZ$|PHP:₱|THB:฿|XAF:FCFA|XCD:EC$|XCG:Cf|XOF:F\u{202f}CFA|XPF:CFPF",
        Language::Japanese => "AUD:A$|BRL:R$|CAD:CA$|CNY:元|EUR:€|GBP:£|HKD:HK$|ILS:₪|INR:₹|JPY:￥|KRW:₩|MXN:MX$|NZD:NZ$|TWD:NT$|USD:$|VND:₫|XAF:FCFA|XCD:EC$|XCG:Cg|XOF:F\u{202f}CFA|XPF:CFPF",
        Language::Korean => "AUD:AU$|BRL:R$|CAD:CA$|CNY:CN¥|EUR:€|GBP:£|HKD:HK$|ILS:₪|INR:₹|JPY:JP¥|KRW:₩|MXN:MX$|NZD:NZ$|TWD:NT$|USD:US$|VND:₫|XAF:FCFA|XCD:EC$|XCG:Cg.|XOF:F\u{202f}CFA|XPF:CFPF",
        Language::Norwegian => "EUR:€|GBP:£|NOK:kr|XCG:Cg.|XOF:F\u{202f}CFA",
        Language::Dutch => "AUD:AU$|BRL:R$|CAD:C$|CNY:CN¥|EUR:€|FJD:FJ$|GBP:£|HKD:HK$|ILS:₪|INR:₹|JPY:JP¥|KRW:₩|MXN:MX$|NZD:NZ$|SBD:SI$|THB:฿|TWD:NT$|USD:US$|VND:₫|XAF:FCFA|XCD:EC$|XCG:Cg.|XOF:F\u{202f}CFA|ZWG:ZiG",
        Language::Polish => "BRL:R$|EUR:€|PLN:zł|XAF:FCFA|XCD:EC$|XOF:F\u{202f}CFA|XPF:CFPF",
        Language::Portuguese => "AUD:AU$|BRL:R$|CAD:CA$|CNY:CN¥|EUR:€|GBP:£|HKD:HK$|ILS:₪|INR:₹|JPY:JP¥|KRW:₩|MXN:MX$|NZD:NZ$|THB:฿|TWD:NT$|USD:US$|VND:₫|XAF:FCFA|XCD:EC$|XCG:Cg.|XOF:F\u{202f}CFA|XPF:CFPF",
        Language::Romanian => "XAF:FCFA|XCG:Cg.|XOF:F\u{202f}CFA|XPF:CFPF",
        Language::Russian => "AUD:A$|BRL:R$|CAD:CA$|CNY:CN¥|EUR:€|GBP:£|HKD:HK$|ILS:₪|INR:₹|JPY:¥|KRW:₩|MXN:MX$|NZD:NZ$|RUB:₽|THB:฿|TMT:ТМТ|TWD:NT$|UAH:₴|USD:$|VND:₫|XAF:FCFA|XCD:EC$|XCG:Cg|XOF:F\u{202f}CFA|XPF:CFPF",
        Language::Swedish => "BBD:Bds$|BMD:BM$|BRL:BR$|BSD:BS$|BZD:BZ$|CAD:CA$|DKK:Dkr|DOP:RD$|EGP:EG£|EUR:€|ILS:₪|ISK:Ikr|JMD:JM$|MXN:MX$|NOK:Nkr|SEK:kr|USD:US$|XAF:FCFA|XCD:EC$|XOF:F\u{202f}CFA|XPF:CFPF",
        Language::Ukrainian => "JPY:¥|UAH:₴|XAF:FCFA|XCG:Cg.|XOF:F\u{202f}CFA|XPF:CFPF",
        Language::Vietnamese => "AUD:AU$|BRL:R$|CAD:CA$|CNY:CN¥|EUR:€|GBP:£|HKD:HK$|ILS:₪|INR:₹|JPY:¥|KRW:₩|MXN:MX$|NZD:NZ$|THB:฿|TWD:NT$|USD:US$|VND:₫|XAF:FCFA|XCD:EC$|XCG:Cg.|XOF:F\u{202f}CFA|XPF:CFPF",
        Language::SimplifiedChinese => "AUD:AU$|BRL:R$|CAD:CA$|CNY:¥|EUR:€|GBP:£|HKD:HK$|ILS:₪|INR:₹|JPY:JP¥|KRW:₩|MXN:MX$|NZD:NZ$|TWD:NT$|USD:US$|VND:₫|XAF:FCFA|XCD:EC$|XCG:Cg.|XOF:F\u{202f}CFA|XPF:CFPF",
        Language::TraditionalChinese => "AUD:AU$|BRL:R$|CAD:CA$|CNY:CN¥|EUR:€|GBP:£|HKD:HK$|ILS:₪|INR:₹|JPY:¥|KRW:￦|MXN:MX$|NZD:NZ$|TWD:$|USD:US$|VND:₫|XAF:FCFA|XCD:EC$|XCG:Cg.|XOF:F\u{202f}CFA|XPF:CFPF",
    }
}

fn digits(currency: &str) -> usize {
    match currency {
        #[rustfmt::skip]
        "AFN" | "ALL" | "BIF" | "CLP" | "COP" | "DJF" | "GNF" | "HUF" | "IDR" | "IQD" | "IRR" | "ISK"
            | "JPY" | "KMF" | "KPW" | "KRW" | "LAK" | "LBP" | "MGA" | "MMK" | "PKR" | "PYG" | "RWF" | "SLL"
            | "SOS" | "SYP" | "UGX" | "VND" | "VUV" | "XAF" | "XOF" | "XPF" | "YER" => 0,
        "BHD" | "JOD" | "KWD" | "LYD" | "OMR" | "TND" => 3,
        _ => 2,
    }
}

/// "€25.00", or "25,00 €" in German.
pub fn price(p: &Price) -> String {
    use Language::*;
    let language = language();
    let code = &*p.currency;
    let known = signs(language).split('|').find_map(|one| one.strip_prefix(code)?.strip_prefix(':'));
    let sign = known.unwrap_or(code);
    let number = format!("{:.*}", digits(code), p.amount);
    let (whole, rest) = number.split_once('.').unwrap_or((&number, ""));
    let mut number = thousands(whole.parse().unwrap_or(0));
    if !rest.is_empty() {
        number = number + manner().decimal + rest;
    }
    let first =
        matches!(language, English | Turkish | Indonesian | Japanese | Korean | SimplifiedChinese | TraditionalChinese);
    match language {
        Dutch | Portuguese => format!("{sign}\u{a0}{number}"),
        // Letters do not touch the number.
        _ if first && sign.ends_with(|c: char| c.is_alphabetic() || c == '.') => format!("{sign}\u{a0}{number}"),
        _ if first => sign.to_owned() + &number,
        _ => format!("{number}\u{a0}{sign}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AMOUNTS: [(f64, &str); 14] = [
        (1234.5, "EUR"),
        (25., "USD"),
        (400., "SEK"),
        (12_000., "JPY"),
        (12_345.6, "GBP"),
        (89.99, "TRY"),
        (150., "DKK"),
        (120., "PLN"),
        (1500., "CZK"),
        (1e6, "XOF"),
        (70., "CHF"),
        (45., "CNY"),
        (99.5, "BRL"),
        (350_000., "IDR"),
    ];

    /// What `Intl` of Node 24 (CLDR 48) writes, with `~` for a space that breaks no line and `^` for a narrow one.
    #[rustfmt::skip]
    const CLDR: [(&str, [&str; 14]); 23] = [
        ("en", ["€1,234.50", "$25.00", "SEK~400.00", "¥12,000", "£12,345.60", "TRY~89.99", "DKK~150.00", "PLN~120.00", "CZK~1,500.00", "F^CFA~1,000,000", "CHF~70.00", "CN¥45.00", "R$99.50", "IDR~350,000"]),
        ("tr", ["€1.234,50", "$25,00", "SEK~400,00", "¥12.000", "£12.345,60", "₺89,99", "DKK~150,00", "PLN~120,00", "CZK~1.500,00", "F^CFA~1.000.000", "CHF~70,00", "CN¥45,00", "R$99,50", "IDR~350.000"]),
        ("cs", ["1~234,50~€", "25,00~US$", "400,00~SEK", "12~000~JP¥", "12~345,60~£", "89,99~TRY", "150,00~DKK", "120,00~PLN", "1~500,00~Kč", "1~000~000~F^CFA", "70,00~CHF", "45,00~CN¥", "99,50~R$", "350~000~IDR"]),
        ("da", ["1.234,50~€", "25,00~US$", "400,00~SEK", "12.000~JP¥", "12.345,60~£", "89,99~TRY", "150,00~kr.", "120,00~PLN", "1.500,00~CZK", "1.000.000~F^CFA", "70,00~CHF", "45,00~CN¥", "99,50~R$", "350.000~IDR"]),
        ("de", ["1.234,50~€", "25,00~$", "400,00~SEK", "12.000~¥", "12.345,60~£", "89,99~TRY", "150,00~DKK", "120,00~PLN", "1.500,00~CZK", "1.000.000~F^CFA", "70,00~CHF", "45,00~CN¥", "99,50~R$", "350.000~IDR"]),
        ("es", ["1234,50~€", "25,00~US$", "400,00~SEK", "12.000~JPY", "12.345,60~GBP", "89,99~TRY", "150,00~DKK", "120,00~PLN", "1500,00~CZK", "1.000.000~XOF", "70,00~CHF", "45,00~CNY", "99,50~BRL", "350.000~IDR"]),
        ("fr", ["1^234,50~€", "25,00~$US", "400,00~SEK", "12^000~JPY", "12^345,60~£GB", "89,99~TRY", "150,00~DKK", "120,00~PLN", "1^500,00~CZK", "1^000^000~F^CFA", "70,00~CHF", "45,00~CNY", "99,50~R$", "350^000~IDR"]),
        ("hu", ["1234,50~EUR", "25,00~USD", "400,00~SEK", "12~000~¥", "12~345,60~GBP", "89,99~TRY", "150,00~DKK", "120,00~PLN", "1500,00~CZK", "1~000~000~F^CFA", "70,00~CHF", "45,00~CNY", "99,50~BRL", "350~000~IDR"]),
        ("id", ["€1.234,50", "US$25,00", "SEK~400,00", "JP¥12.000", "£12.345,60", "TRY~89,99", "DKK~150,00", "PLN~120,00", "CZK~1.500,00", "F^CFA~1.000.000", "CHF~70,00", "CN¥45,00", "R$99,50", "Rp~350.000"]),
        ("it", ["1234,50~€", "25,00~USD", "400,00~SEK", "12.000~JPY", "12.345,60~£", "89,99~TRY", "150,00~DKK", "120,00~PLN", "1500,00~CZK", "1.000.000~F^CFA", "70,00~CHF", "45,00~CN¥", "99,50~BRL", "350.000~IDR"]),
        ("ja", ["€1,234.50", "$25.00", "SEK~400.00", "￥12,000", "£12,345.60", "TRY~89.99", "DKK~150.00", "PLN~120.00", "CZK~1,500.00", "F^CFA~1,000,000", "CHF~70.00", "元~45.00", "R$99.50", "IDR~350,000"]),
        ("ko", ["€1,234.50", "US$25.00", "SEK~400.00", "JP¥12,000", "£12,345.60", "TRY~89.99", "DKK~150.00", "PLN~120.00", "CZK~1,500.00", "F^CFA~1,000,000", "CHF~70.00", "CN¥45.00", "R$99.50", "IDR~350,000"]),
        ("nb", ["1~234,50~€", "25,00~USD", "400,00~SEK", "12~000~JPY", "12~345,60~£", "89,99~TRY", "150,00~DKK", "120,00~PLN", "1~500,00~CZK", "1~000~000~F^CFA", "70,00~CHF", "45,00~CNY", "99,50~BRL", "350~000~IDR"]),
        ("nl", ["€~1.234,50", "US$~25,00", "SEK~400,00", "JP¥~12.000", "£~12.345,60", "TRY~89,99", "DKK~150,00", "PLN~120,00", "CZK~1.500,00", "F^CFA~1.000.000", "CHF~70,00", "CN¥~45,00", "R$~99,50", "IDR~350.000"]),
        ("pl", ["1234,50~€", "25,00~USD", "400,00~SEK", "12~000~JPY", "12~345,60~GBP", "89,99~TRY", "150,00~DKK", "120,00~zł", "1500,00~CZK", "1~000~000~F^CFA", "70,00~CHF", "45,00~CNY", "99,50~R$", "350~000~IDR"]),
        ("pt-BR", ["€~1.234,50", "US$~25,00", "SEK~400,00", "JP¥~12.000", "£~12.345,60", "TRY~89,99", "DKK~150,00", "PLN~120,00", "CZK~1.500,00", "F^CFA~1.000.000", "CHF~70,00", "CN¥~45,00", "R$~99,50", "IDR~350.000"]),
        ("ro", ["1.234,50~EUR", "25,00~USD", "400,00~SEK", "12.000~JPY", "12.345,60~GBP", "89,99~TRY", "150,00~DKK", "120,00~PLN", "1.500,00~CZK", "1.000.000~F^CFA", "70,00~CHF", "45,00~CNY", "99,50~BRL", "350.000~IDR"]),
        ("ru", ["1~234,50~€", "25,00~$", "400,00~SEK", "12~000~¥", "12~345,60~£", "89,99~TRY", "150,00~DKK", "120,00~PLN", "1~500,00~CZK", "1~000~000~F^CFA", "70,00~CHF", "45,00~CN¥", "99,50~R$", "350~000~IDR"]),
        ("sv", ["1~234,50~€", "25,00~US$", "400,00~kr", "12~000~JPY", "12~345,60~GBP", "89,99~TRY", "150,00~Dkr", "120,00~PLN", "1~500,00~CZK", "1~000~000~F^CFA", "70,00~CHF", "45,00~CNY", "99,50~BR$", "350~000~IDR"]),
        ("uk", ["1~234,50~EUR", "25,00~USD", "400,00~SEK", "12~000~¥", "12~345,60~GBP", "89,99~TRY", "150,00~DKK", "120,00~PLN", "1~500,00~CZK", "1~000~000~F^CFA", "70,00~CHF", "45,00~CNY", "99,50~BRL", "350~000~IDR"]),
        ("vi", ["1.234,50~€", "25,00~US$", "400,00~SEK", "12.000~¥", "12.345,60~£", "89,99~TRY", "150,00~DKK", "120,00~PLN", "1.500,00~CZK", "1.000.000~F^CFA", "70,00~CHF", "45,00~CN¥", "99,50~R$", "350.000~IDR"]),
        ("zh-CN", ["€1,234.50", "US$25.00", "SEK~400.00", "JP¥12,000", "£12,345.60", "TRY~89.99", "DKK~150.00", "PLN~120.00", "CZK~1,500.00", "F^CFA~1,000,000", "CHF~70.00", "¥45.00", "R$99.50", "IDR~350,000"]),
        ("zh-TW", ["€1,234.50", "US$25.00", "SEK~400.00", "¥12,000", "£12,345.60", "TRY~89.99", "DKK~150.00", "PLN~120.00", "CZK~1,500.00", "F^CFA~1,000,000", "CHF~70.00", "CN¥45.00", "R$99.50", "IDR~350,000"]),
    ];

    #[test]
    fn an_amount_is_written_as_in_the_cldr() {
        let mut wrong = Vec::new();
        for language in Language::ALL {
            let cldr = CLDR.iter().find(|(code, _)| *code == language.code()).unwrap().1;
            crate::words::speak(*language);
            for ((amount, currency), cldr) in AMOUNTS.into_iter().zip(cldr) {
                let ours = price(&Price { amount, currency: currency.into() });
                let cldr = cldr.replace('~', "\u{a0}").replace('^', "\u{202f}");
                if ours != cldr {
                    wrong.push(format!("{}: {ours:?} instead of {cldr:?}", language.code()));
                }
            }
        }
        crate::words::speak(Language::English);
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    #[test]
    fn some_currencies_have_no_cents_and_some_have_three_digits() {
        crate::words::speak(Language::English);
        let of = |amount, currency: &str| price(&Price { amount, currency: currency.into() });
        assert_eq!((of(25.4, "KRW"), of(7.25, "KWD")), ("₩25".into(), "KWD\u{a0}7.250".into()));
        assert_eq!(of(999.999, "EUR"), "€1,000.00");
    }
}
