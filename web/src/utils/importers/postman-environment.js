import { BrunoError } from 'utils/common/error';
import { postmanToBrunoEnvironment } from '@usebruno/converters';
import { coerceEnvName, dedupeImportedSecrets } from '@usebruno/common/utils';

const importEnvironment = async (parsedFiles) => {
  try {
    const valid = [];
    const invalid = [];

    for (const parsedFile of parsedFiles) {
      try {
        const environment = postmanToBrunoEnvironment(parsedFile.content);
        // 少数 Postman 导出会丢掉顶层 name；此时用文件名兜底，避免整份环境被判废。
        const fallbackName = (parsedFile.fileName || '')
          .replace(/\.postman_environment\.json$/i, '')
          .replace(/\.json$/i, '');
        const name = coerceEnvName(environment.name) ?? coerceEnvName(fallbackName);
        if (name === null) {
          throw new BrunoError('Invalid environment: missing or invalid name');
        }
        valid.push({ ...environment, name, variables: dedupeImportedSecrets(environment.variables), filePath: parsedFile.filePath, fileName: parsedFile.fileName });
      } catch (err) {
        console.error(`Error processing file: ${parsedFile.fileName}`, err);
        invalid.push({ fileName: parsedFile.fileName, error: err.message });
      }
    }

    return { valid, invalid };
  } catch (err) {
    console.log(err);
    throw err instanceof BrunoError ? err : new BrunoError('Import Environment failed');
  }
};

export default importEnvironment;
