;;; nlprule-synonyms.el --- Synonyms that fit the sentence, from nlprule-server  -*- lexical-binding: t; -*-

;; Version: 0.1.0
;; Package-Requires: ((emacs "27.1"))
;; Keywords: convenience, languages, wp
;; URL: https://github.com/render-vu/nlprule

;;; Commentary:

;; `nlprule-synonyms' replaces the word at point with a synonym from the
;; `/synonyms' endpoint of nlprule-server (see server/README.md).  The
;; server looks up the lemma of the word in its sentence and inflects every
;; synonym like it, so the candidates go in as they are: "corrieron" ->
;; "anduvieron", "se apresuraron"; "una casa grande" -> "gigantesca".
;;
;; The candidates are grouped by sense (vertico and the default completion
;; UI show the groups as headers), antonyms last; the annotation shows the
;; entry of the thesaurus, its notes and whether a noun changes gender.  In
;; a read-only buffer the chosen word goes to the kill ring.
;;
;;   (use-package nlprule-synonyms
;;     :load-path "~/src/nlprule/emacs"
;;     :commands nlprule-synonyms)
;;
;; It uses the server of `nlprule-complete-url'.

;;; Code:

(require 'nlprule-complete)
(require 'cl-lib)
(require 'subr-x)

(defcustom nlprule-synonyms-context-chars 600
  "Characters of text on each side of the word sent as context.
The context never crosses the paragraph."
  :type 'integer
  :group 'nlprule-complete)

(defcustom nlprule-synonyms-timeout 2
  "Seconds to wait for the server."
  :type 'number
  :group 'nlprule-complete)

(defconst nlprule-synonyms--categories
  '((?N . "sustantivo") (?V . "verbo") (?A . "adjetivo") (?R . "adverbio")
    (?D . "determinante") (?P . "pronombre") (?S . "preposición")
    (?C . "conjunción") (?I . "interjección"))
  "Names of the parts of speech, by the first letter of their EAGLES tag.")

(defun nlprule-synonyms--category (pos)
  "The name of the part of speech of the tag POS."
  (or (and (> (length pos) 0)
           (alist-get (aref pos 0) nlprule-synonyms--categories))
      "sin categoría"))

(defun nlprule-synonyms--annotation (synonym)
  "The annotation of SYNONYM, an item of the server answer."
  (let ((form (alist-get 'form synonym))
        (lemma (alist-get 'lemma synonym)))
    (string-join
     (delq nil (list (unless (string= (downcase form) (downcase lemma)) lemma)
                     (alist-get 'note synonym)
                     (when (alist-get 'other_gender synonym) "otro género")))
     " · ")))

(defun nlprule-synonyms--candidates (answer)
  "Candidate strings from the server ANSWER, in its order.
Each carries its group (reading and sense) and its annotation as
text properties; a form listed twice is kept the first time."
  (let ((seen (make-hash-table :test #'equal))
        (candidates nil))
    (cl-flet ((add (synonym group)
                (let ((form (alist-get 'form synonym)))
                  (unless (gethash form seen)
                    (puthash form t seen)
                    (push (propertize form
                                      'nlprule-group group
                                      'nlprule-annotation
                                      (nlprule-synonyms--annotation synonym))
                          candidates)))))
      (dolist (reading (alist-get 'readings answer))
        (let* ((title (format "%s, %s" (alist-get 'lemma reading)
                              (nlprule-synonyms--category
                               (alist-get 'pos reading))))
               (senses (alist-get 'senses reading))
               (n 0))
          (dolist (sense senses)
            (setq n (1+ n))
            (dolist (synonym sense)
              (add synonym (if (cdr senses)
                               (format "%s · acepción %d" title n)
                             title))))
          (dolist (synonym (alist-get 'antonyms reading))
            (add synonym (format "%s · antónimos" title))))))
    (nreverse candidates)))

(defun nlprule-synonyms--group (candidate transform)
  "The group of CANDIDATE, or CANDIDATE itself if TRANSFORM."
  (if transform
      candidate
    (get-text-property 0 'nlprule-group candidate)))

(defun nlprule-synonyms--annotate (candidate)
  "The annotation of CANDIDATE."
  (let ((annotation (get-text-property 0 'nlprule-annotation candidate)))
    (unless (string-empty-p annotation)
      (concat "  " annotation))))

(defun nlprule-synonyms--table (candidates)
  "A completion table over CANDIDATES that keeps their order and groups."
  (lambda (string pred action)
    (if (eq action 'metadata)
        '(metadata (category . nlprule-synonym)
                   (group-function . nlprule-synonyms--group)
                   (annotation-function . nlprule-synonyms--annotate)
                   (display-sort-function . identity)
                   (cycle-sort-function . identity))
      (complete-with-action action candidates string pred))))

(defun nlprule-synonyms--request (text offset)
  "Ask the server for the synonyms of the word at OFFSET of TEXT."
  (let ((nlprule-complete-timeout nlprule-synonyms-timeout))
    (nlprule-complete--post
     "/synonyms" `(("text" . ,text) ("offset" . ,(number-to-string offset))))))

;;;###autoload
(defun nlprule-synonyms ()
  "Replace the word at point with a synonym that fits the sentence.
The synonyms come from nlprule-server, already inflected like the
word.  In a read-only buffer the chosen one goes to the kill ring."
  (interactive)
  (let* ((bounds (or (bounds-of-thing-at-point 'word)
                     (user-error "No hay ninguna palabra en el cursor")))
         (start (max (- (car bounds) nlprule-synonyms-context-chars)
                     (save-excursion (goto-char (car bounds))
                                     (backward-paragraph)
                                     (point))))
         (end (min (+ (cdr bounds) nlprule-synonyms-context-chars)
                   (save-excursion (goto-char (cdr bounds))
                                   (forward-paragraph)
                                   (point))))
         (text (buffer-substring-no-properties start end))
         (answer (condition-case err
                     (nlprule-synonyms--request text (- (car bounds) start))
                   (error (user-error "nlprule-server: %s"
                                      (error-message-string err)))))
         (word (alist-get 'word answer))
         (beg (+ start (alist-get 'start answer)))
         (fin (+ start (alist-get 'end answer)))
         (candidates (or (nlprule-synonyms--candidates answer)
                         (user-error "No hay sinónimos de «%s»" word)))
         (choice (completing-read (format "Sinónimo de «%s»: " word)
                                  (nlprule-synonyms--table candidates))))
    (cond
     ((string-empty-p choice))
     (buffer-read-only
      (kill-new choice)
      (message "«%s» copiado" choice))
     ((not (string= (buffer-substring-no-properties beg fin) word))
      (user-error "El texto cambió"))
     (t
      (goto-char beg)
      (delete-region beg fin)
      (insert choice)))))

(provide 'nlprule-synonyms)
;;; nlprule-synonyms.el ends here
