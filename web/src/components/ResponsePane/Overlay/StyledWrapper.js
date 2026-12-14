import styled, { keyframes } from 'styled-components';
import { rgba } from 'polished';

// 从左到右无限巡回：条带自身宽度 35%，位移到「完全移出右侧」
const marquee = keyframes`
  0% {
    transform: translateX(-100%);
  }
  100% {
    transform: translateX(286%);
  }
`;

const getAccent = (props) => props.theme?.button2?.color?.primary?.bg || props.theme?.primary?.solid || props.theme?.brand || '#e07b39';

const StyledWrapper = styled.div`
  position: relative;
  display: flex;
  flex-direction: column;
  flex: 1 1 auto;
  min-height: 0;
  width: 100%;
  overflow: hidden;

  .progress-track {
    position: relative;
    flex: 0 0 auto;
    height: 3px;
    width: 100%;
    overflow: hidden;
    border-radius: 999px;
    background-color: ${(props) => rgba(getAccent(props), 0.14)};
  }

  .progress-bar {
    position: absolute;
    top: 0;
    bottom: 0;
    left: 0;
    width: 35%;
    border-radius: 999px;
    background: linear-gradient(
      90deg,
      ${(props) => rgba(getAccent(props), 0)} 0%,
      ${(props) => getAccent(props)} 50%,
      ${(props) => rgba(getAccent(props), 0)} 100%
    );
    animation: ${marquee} 1.25s cubic-bezier(0.45, 0, 0.55, 1) infinite;
    will-change: transform;
  }

  .overlay {
    flex: 1 1 auto;
    min-height: 0;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    overflow: hidden;
    text-align: center;
    padding: 1rem;
  }

  .loading-text {
    color: ${(props) => props.theme.text};
    opacity: 0.72;
    font-size: ${(props) => props.theme.font?.size?.sm || '0.8125rem'};
    letter-spacing: 0.01em;
  }

  @media (prefers-reduced-motion: reduce) {
    .progress-bar {
      animation-duration: 4s;
    }
  }
`;

export default StyledWrapper;
