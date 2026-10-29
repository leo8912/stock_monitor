//! 各行情源共享的规约/工具（对应 Python 版 basequotation.BaseQuotation）。

/// 按每请求上限切分并拼接为逗号连接的请求串。
///
/// 对应 Python 版 `BaseQuotation.gen_stock_list()`：
/// - 数量不超过 `max_num` 时仅一个请求串
/// - 否则按 `max_num` 分批
pub fn gen_request_batches(prefixed_codes: &[String], max_num: usize) -> Vec<String> {
    if max_num >= prefixed_codes.len() {
        return vec![prefixed_codes.join(",")];
    }
    prefixed_codes
        .chunks(max_num)
        .map(|chunk| chunk.join(","))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn batches() {
        let codes: Vec<String> = (0i32..1001).map(|i| format!("sh00000{i}")).collect();
        let batches = gen_request_batches(&codes, 800);
        assert_eq!(batches.len(), 2);
        assert_eq!(batches[0].split(',').count(), 800);
        assert_eq!(batches[1].split(',').count(), 201);
    }

    #[test]
    fn single_batch_when_under_limit() {
        let codes = vec!["sh600000".to_string(), "sz000001".to_string()];
        let batches = gen_request_batches(&codes, 800);
        assert_eq!(batches, vec!["sh600000,sz000001"]);
    }
}
