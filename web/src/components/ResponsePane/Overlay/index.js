import React from 'react';
import StyledWrapper from './StyledWrapper';

/**
 * 发送中的响应区占位视图（对齐 Postman 的体感）：
 *   - 顶部一条从左到右循环的跑马灯进展条；
 *   - 正文只显示「正在发送请求…」，旧响应已被清空；
 *   - 取消入口统一放在请求 URL 行的发送按钮上（按钮此时变成「取消」）。
 */
const ResponseLoadingOverlay = ({ item }) => {
  const isQueued = item?.requestState === 'queued';

  return (
    <StyledWrapper className="w-full" data-testid="response-loading-overlay">
      <div className="progress-track" role="progressbar" aria-label="Sending request" aria-live="polite">
        <div className="progress-bar" />
      </div>
      <div className="overlay">
        <div className="loading-text" data-testid="response-loading-text">
          {isQueued ? 'Queued...' : 'Sending request...'}
        </div>
      </div>
    </StyledWrapper>
  );
};

export default ResponseLoadingOverlay;
