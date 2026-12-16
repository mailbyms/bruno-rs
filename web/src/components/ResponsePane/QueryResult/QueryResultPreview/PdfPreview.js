import React, { useEffect, useState } from 'react';

// Uses the WebView2/Chromium built-in PDF viewer via a blob URL, so no PDF
// rendering library (pdfjs-dist/react-pdf) is bundled in the app.
const PdfPreview = ({ dataBuffer }) => {
  const [pdfUrl, setPdfUrl] = useState(null);
  const [error, setError] = useState(false);

  useEffect(() => {
    if (!dataBuffer) {
      setPdfUrl(null);
      return undefined;
    }

    let objectUrl = null;
    try {
      const binary = atob(dataBuffer);
      const bytes = new Uint8Array(binary.length);
      for (let i = 0; i < binary.length; i += 1) {
        bytes[i] = binary.charCodeAt(i);
      }
      objectUrl = URL.createObjectURL(new Blob([bytes], { type: 'application/pdf' }));
      setPdfUrl(objectUrl);
      setError(false);
    } catch (err) {
      setPdfUrl(null);
      setError(true);
    }

    return () => {
      if (objectUrl) {
        URL.revokeObjectURL(objectUrl);
      }
    };
  }, [dataBuffer]);

  if (error) {
    return (
      <div className="p-4 flex items-center justify-center h-full text-sm text-red-600">
        Unable to preview PDF
      </div>
    );
  }

  if (!pdfUrl) {
    return null;
  }

  return (
    <div
      className="preview-pdf"
      style={{ height: '100%', overflow: 'hidden', maxHeight: 'calc(100vh - 220px)' }}
    >
      <iframe
        src={pdfUrl}
        title="PDF preview"
        style={{ width: '100%', height: '100%', minHeight: '480px', border: 'none' }}
      />
    </div>
  );
};

export default PdfPreview;
