//! `client.account()` through a fake transport with the captures as answers.

mod common;

use common::{client, fixture, ok, q, status};
use onlineproxy_rs_api::ApiErrorKind;

#[tokio::test]
async fn payment_amounts_are_numbers_bonus_may_be_null() {
    let (client, fake) = client(vec![ok(fixture("get_api_v1_user_payment_200"))]);
    let balances = client.account().payment().await.unwrap();
    let payment = balances.payment.unwrap();
    assert_eq!(
        (payment.balance, payment.spent, payment.income_usd),
        (97.5, 2.5, 0.0)
    );
    assert_eq!(balances.bonus, None);
    assert_eq!(fake.last().path(), "v1/user/payment");
}

#[tokio::test]
async fn check_balance_price_and_count() {
    let (client, fake) = client(vec![
        ok(fixture("get_api_v1_user_payment_check-balance_200")),
        status(422, fixture("get_api_v1_user_payment_check-balance_422")),
    ]);
    let check = client.account().check_balance("1.00", 1).await.unwrap();
    assert!(check.enough);
    assert_eq!(check.lack, "0.00");
    assert_eq!(check.balance_left, "96.50");
    let calls = fake.calls();
    assert_eq!(calls[0].path(), "v1/user/payment/check-balance");
    assert_eq!(calls[0].query(), q(&[("price", "1.00"), ("count", "1")]));
    let error = client.account().check_balance("", 0).await.unwrap_err();
    assert_eq!(error.kind(), Some(ApiErrorKind::Validation));
    assert_eq!(
        error.api().unwrap().errors["count"],
        vec!["The count field is required."]
    );
}

#[tokio::test]
async fn periods_unwrapped() {
    let (client, fake) = client(vec![ok(fixture("get_api_v1_config_periods_200"))]);
    assert_eq!(client.account().periods().await.unwrap(), vec![1, 7, 14]);
    assert_eq!(fake.last().path(), "v1/config/periods");
}

#[tokio::test]
async fn fee_percent_a_number_min_a_string() {
    let (client, fake) = client(vec![ok(fixture("get_api_v1_config_fee_200"))]);
    let fee = client.account().fee().await.unwrap();
    assert_eq!((fee.percent, fee.min.as_str()), (30.0, "0.30"));
    assert_eq!(fake.last().path(), "v1/config/fee");
}
