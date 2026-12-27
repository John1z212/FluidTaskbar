//! What foreign money and coins are worth, as two free services tell it.

use serde_json::Value;

use crate::{
    calc::grouped,
    speech::{figures, say},
};

pub const RATES: (&str, &str) = ("open.er-api.com", "/v6/latest/USD");
pub const COINS: (&str, &str) = (
    "api.coingecko.com",
    "/api/v3/simple/price?ids=bitcoin,ethereum,binancecoin,solana,ripple,dogecoin,cardano,the-open-network\
     &vs_currencies=usd&include_24hr_change=true",
);

/// The sign of each kind of money, and its name.
pub const MONEY: [(&str, (&str, &str)); 10] = [
    ("USD", ("Đô la Mỹ", "US dollar")),
    ("EUR", ("Euro", "Euro")),
    ("GBP", ("Bảng Anh", "British pound")),
    ("JPY", ("Yên Nhật", "Japanese yen")),
    ("CNY", ("Nhân dân tệ", "Chinese yuan")),
    ("KRW", ("Won Hàn Quốc", "South Korean won")),
    ("THB", ("Baht Thái", "Thai baht")),
    ("SGD", ("Đô la Singapore", "Singapore dollar")),
    ("AUD", ("Đô la Úc", "Australian dollar")),
    ("TWD", ("Đô la Đài Loan", "New Taiwan dollar")),
];

const NAMES: [(&str, &str, &str); 8] = [
    ("bitcoin", "BTC", "Bitcoin"),
    ("ethereum", "ETH", "Ethereum"),
    ("binancecoin", "BNB", "BNB"),
    ("solana", "SOL", "Solana"),
    ("ripple", "XRP", "XRP"),
    ("dogecoin", "DOGE", "Dogecoin"),
    ("cardano", "ADA", "Cardano"),
    ("the-open-network", "TON", "Toncoin"),
];

#[derive(Clone, Debug, PartialEq)]
pub struct Price {
    /// Such as "USD" or "BTC".
    pub sign: String,
    /// In Vietnamese and in English.
    pub name: (&'static str, &'static str),
    /// In đồng for money, in dollars for coins.
    pub worth: f64,
    /// In percent, since yesterday.
    pub change: Option<f64>,
}

/// `None` if that is no answer.
pub fn read_rates(answer: &str) -> Option<Vec<Price>> {
    let all: Value = serde_json::from_str(answer).ok()?;
    let rates = all.get("rates")?;
    let of = |sign: &str| rates.get(sign)?.as_f64().filter(|rate| *rate > 0.0);
    let dong = of("VND")?;
    let price = |(sign, name): &(&str, (&'static str, &'static str))| {
        Some(Price { sign: (*sign).into(), name: *name, worth: dong / of(sign)?, change: None })
    };
    let prices: Vec<Price> = MONEY.iter().filter_map(price).collect();
    (!prices.is_empty()).then_some(prices)
}

pub fn read_coins(answer: &str) -> Option<Vec<Price>> {
    let all: Value = serde_json::from_str(answer).ok()?;
    let price = |(id, sign, name): &(&str, &str, &'static str)| {
        let coin = all.get(id)?;
        let worth = coin.get("usd")?.as_f64()?;
        let change = coin.get("usd_24h_change").and_then(Value::as_f64);
        Some(Price { sign: (*sign).into(), name: (*name, *name), worth, change })
    };
    let prices: Vec<Price> = NAMES.iter().filter_map(price).collect();
    (!prices.is_empty()).then_some(prices)
}

/// With as many figures as matter: "26.312", "172,4", "0,1234".
pub fn worth_text(worth: f64) -> String {
    let places = match worth.abs() {
        1000.0.. => 0,
        100.0.. => 1,
        1.0.. => 2,
        _ => 4,
    };
    let text = format!("{worth:.places$}");
    let (whole, part) = text.split_once('.').unwrap_or((&text, ""));
    let whole = grouped(whole);
    let point = say(',', '.');
    if part.is_empty() { whole } else { format!("{whole}{point}{part}") }
}

/// Such as "+4,0%".
pub fn change_text(percent: f64) -> String {
    figures(format!("{percent:+.1}%"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn money_is_told_in_dong() {
        let rates = read_rates(r#"{"rates":{"USD":1,"EUR":0.8,"VND":26000,"JPY":0}}"#).unwrap();
        let all: Vec<(&str, f64)> = rates.iter().map(|price| (price.sign.as_str(), price.worth)).collect();
        assert_eq!(all, [("USD", 26_000.0), ("EUR", 32_500.0)]);
        assert!(read_rates(r#"{"rates":{"USD":1}}"#).is_none() && read_rates("<html>").is_none());
    }

    #[test]
    fn coins_come_with_their_change() {
        let coins = read_coins(r#"{"bitcoin":{"usd":48778,"usd_24h_change":4.004},"solana":{"usd":60.53}}"#).unwrap();
        assert_eq!((coins.len(), coins[0].sign.as_str(), coins[1].change), (2, "BTC", None));
        assert_eq!(coins[0].change.map(change_text).as_deref(), Some("+4,0%"));
        assert_eq!(change_text(-0.31), "-0,3%");
        assert!(read_coins("{}").is_none());
    }

    #[test]
    fn a_worth_has_as_many_figures_as_matter() {
        let all = [26_312.4, 1_234_567.0, 172.44, 18.1, 0.123_44, 999.96].map(worth_text);
        assert_eq!(all, ["26.312", "1.234.567", "172,4", "18,10", "0,1234", "1.000,0"]);
    }
}
