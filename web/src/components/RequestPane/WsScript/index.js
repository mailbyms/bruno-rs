import React from 'react';
import get from 'lodash/get';
import find from 'lodash/find';
import { useDispatch, useSelector } from 'react-redux';
import { updateWsScript } from 'providers/ReduxStore/slices/collections';
import { saveRequest } from 'providers/ReduxStore/slices/collections/actions';
import { updateScriptPaneTab } from 'providers/ReduxStore/slices/tabs';
import { Tabs, TabsList, TabsTrigger } from 'components/Tabs';
import StatusDot from 'components/StatusDot';
import { WS_SCRIPT_KEYS, WS_SCRIPT_TYPES } from 'utils/wsScripts';
// 与 gRPC 脚本页共用同一个编辑器外壳（刷新/滚动、错误行定位都在里面）
import ScriptEditorPane from 'components/RequestPane/GrpcScript/ScriptEditorPane';

// 键是 `request.script.<hook>` 里的 hook 名；顺序由 WS_SCRIPT_KEYS 决定。
const HOOKS = {
  beforeConnect: {
    label: 'Before Connect',
    // 建连前能改 URL / Headers，所以 req 的提示要给
    showHintsFor: ['bru', 'req'],
    errorMessageKey: 'beforeConnectScriptErrorMessage'
  },
  beforeMessageSend: {
    label: 'Before Message Send',
    showHintsFor: ['bru', 'req'],
    errorMessageKey: 'beforeMessageSendScriptErrorMessage'
  },
  afterMessageReceive: {
    label: 'After Message Receive',
    // 收到消息后 `res` / `pm.response` 才有内容
    showHintsFor: ['bru', 'res'],
    errorMessageKey: 'afterMessageReceiveScriptErrorMessage'
  }
};

const WsScript = ({ item, collection, handleRun }) => {
  const dispatch = useDispatch();
  const tabs = useSelector((state) => state.tabs.tabs);
  const activeTabUid = useSelector((state) => state.tabs.activeTabUid);
  const focusedTab = find(tabs, (t) => t.uid === activeTabUid);

  const request = item.draft ? item.draft.request : item.request;
  const panes = WS_SCRIPT_KEYS.map((hook) => ({
    hook,
    scriptType: WS_SCRIPT_TYPES[hook],
    ...HOOKS[hook],
    code: get(request, `script.${hook}`, '')
  }));

  const scriptPaneTab = focusedTab?.scriptPaneTab;
  const selectedPane = panes.find((pane) => pane.scriptType === scriptPaneTab);
  // 打开时优先落在已经写了代码的那个钩子上，免得已保存的脚本被藏起来
  const activeTab = (selectedPane || panes.find((pane) => pane.code?.trim().length) || panes[0]).scriptType;

  const onSave = () => dispatch(saveRequest(item.uid, collection.uid));

  return (
    <div className="w-full h-full flex flex-col">
      <Tabs
        value={activeTab}
        onValueChange={(tab) => dispatch(updateScriptPaneTab({ uid: item.uid, scriptPaneTab: tab }))}
      >
        <TabsList dataTestId="ws-script-sub-tabs">
          {panes.map(({ hook, label, scriptType, code, errorMessageKey }) => (
            <TabsTrigger key={hook} value={scriptType}>
              {label}
              {code?.trim().length > 0 && <StatusDot type={item[errorMessageKey] ? 'error' : 'default'} />}
            </TabsTrigger>
          ))}
        </TabsList>

        {panes.map(({ hook, scriptType, showHintsFor, code }) => (
          <ScriptEditorPane
            key={hook}
            item={item}
            collection={collection}
            scriptType={scriptType}
            value={code}
            isActive={activeTab === scriptType}
            showHintsFor={showHintsFor}
            onEdit={(script) => dispatch(updateWsScript({ hook, script, itemUid: item.uid, collectionUid: collection.uid }))}
            onRun={handleRun}
            onSave={onSave}
          />
        ))}
      </Tabs>
    </div>
  );
};

export default WsScript;
