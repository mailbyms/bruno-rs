import classnames from 'classnames';
import React from 'react';
import { useSelector, useDispatch } from 'react-redux';
import { updateActivePreferencesTab } from 'providers/ReduxStore/slices/app';
import {
  IconSettings,
  IconPalette,
  IconBrowser,
  IconUserCircle,
  IconKeyboard,
  IconDatabase,
  IconCertificate
} from '@tabler/icons';

import General from './General';
import Themes from './Themes';
import Proxy from './ProxySettings';
import Display from './Display';
import Keybindings from './Keybindings';

import ClientCertSettings from './ClientCertSettings';

import StyledWrapper from './StyledWrapper';
import Cache from './Cache/index';

const Preferences = () => {
  const dispatch = useDispatch();
  const tab = useSelector((state) => state.app.activePreferencesTab);

  const setTab = (tab) => {
    dispatch(updateActivePreferencesTab({ tab }));
  };

  const getTabClassname = (tabName) => {
    return classnames(`tab select-none ${tabName}`, {
      active: tabName === tab
    });
  };

  const getTabPanel = (tab) => {
    switch (tab) {
      case 'general': {
        return <General />;
      }

      case 'themes': {
        return <Themes />;
      }

      case 'proxy': {
        return <Proxy />;
      }

      case 'display': {
        return <Display />;
      }

      case 'keybindings': {
        return <Keybindings />;
      }

      case 'cache': {
        return <Cache />;
      }

      case 'clientCert': {
        return <ClientCertSettings />;
      }

      // AI / Support / Beta 三个页面已移除。activePreferencesTab 只存在内存里，
      // 但旧的 tab 名仍可能从持久化状态或深链进来，统一回落到 General。
      default: {
        return <General />;
      }
    }
  };

  return (
    <StyledWrapper className="h-full">
      <div className="flex flex-row gap-2 h-full">
        <div className="flex flex-col items-center tabs tablist" role="tablist">
          <div className={getTabClassname('general')} role="tab" onClick={() => setTab('general')}>
            <IconSettings size={16} strokeWidth={1.5} />
            General
          </div>
          <div className={getTabClassname('themes')} role="tab" onClick={() => setTab('themes')}>
            <IconPalette size={16} strokeWidth={1.5} />
            Themes
          </div>
          <div className={getTabClassname('display')} role="tab" onClick={() => setTab('display')}>
            <IconBrowser size={16} strokeWidth={1.5} />
            Display
          </div>
          <div className={getTabClassname('proxy')} role="tab" onClick={() => setTab('proxy')}>
            <IconUserCircle size={16} strokeWidth={1.5} />
            Proxy
          </div>
          <div className={getTabClassname('clientCert')} role="tab" onClick={() => setTab('clientCert')}>
            <IconCertificate size={16} strokeWidth={1.5} />
            Client Certificates
          </div>
          <div className={getTabClassname('keybindings')} role="tab" onClick={() => setTab('keybindings')}>
            <IconKeyboard size={16} strokeWidth={1.5} />
            Keybindings
          </div>
          <div className={getTabClassname('cache')} role="tab" onClick={() => setTab('cache')}>
            <IconDatabase size={16} strokeWidth={1.5} />
            Cache
          </div>
        </div>
        <section
          className="flex flex-grow ps-2 pe-4 pt-2 pb-6 p-[12px] tab-panel"
          role="tabpanel"
          id={`${tab}-panel`}
          aria-labelledby={`${tab}-tab`}
        >
          {getTabPanel(tab)}
        </section>
      </div>
    </StyledWrapper>
  );
};

export default Preferences;
