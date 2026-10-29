// 临时调试：批量 vs 单码解析差异定位（用后即删）
#[tokio::main]
async fn main() {
    let sina = easyquotation::Sina::build(&["600000", "000001", "600519"]).unwrap();
    let rows = sina
        .real(&["600000", "000001", "600519"], false)
        .await
        .unwrap();
    println!("batch keys: {:?}", rows.keys().collect::<Vec<_>>());

    let single = easyquotation::Sina::build(&["000001"]).unwrap();
    let one = single.real(&["000001"], false).await.unwrap();
    println!("single keys: {:?}", one.keys().collect::<Vec<_>>());
}
