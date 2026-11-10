;;; nlprule-synonyms-tests.el --- Tests for nlprule-synonyms  -*- lexical-binding: t; -*-

;; Run with:
;;   LANG=C.UTF-8 emacs -Q --batch -L emacs -l emacs/nlprule-synonyms-tests.el -f ert-run-tests-batch-and-exit
;; The integration tests run only if nlprule-server answers /synonyms at
;; $NLPRULE_SERVER_URL (default http://localhost:8011).

;;; Code:

(require 'ert)
(require 'cl-lib)
(require 'nlprule-synonyms)

(defvar nlprule-synonyms-tests--url
  (or (getenv "NLPRULE_SERVER_URL") "http://localhost:8011"))

(defconst nlprule-synonyms-tests--answer
  (json-parse-string
   "{\"word\": \"banco\", \"start\": 15, \"end\": 20, \"readings\": [
      {\"lemma\": \"banco\", \"pos\": \"NCMS000\", \"antonyms\": [], \"senses\": [
        [{\"form\": \"banqueta\", \"lemma\": \"banqueta\", \"pos\": \"NCFS000\", \"other_gender\": true},
         {\"form\": \"taburete\", \"lemma\": \"taburete\", \"pos\": \"NCMS000\", \"note\": \"fig.\"}],
        [{\"form\": \"asiento\", \"lemma\": \"asiento\", \"pos\": \"NCMS000\"},
         {\"form\": \"taburete\", \"lemma\": \"taburete\", \"pos\": \"NCMS000\"}]]},
      {\"lemma\": \"ahorrativo\", \"pos\": \"AQ0MS0\", \"senses\": [
        [{\"form\": \"austeros\", \"lemma\": \"austero\", \"pos\": \"AQ0MP0\"}]],
       \"antonyms\": [{\"form\": \"gastadores\", \"lemma\": \"gastador\", \"pos\": \"AQ0MP0\"}]}]}"
   :object-type 'alist :array-type 'list :false-object nil :null-object nil)
  "An answer of the server, as `nlprule-complete--post' parses it.")

(defun nlprule-synonyms-tests--server-up-p ()
  (let ((nlprule-complete-url nlprule-synonyms-tests--url))
    (ignore-errors (nlprule-synonyms--request "Hola" 0) t)))

;;; Unit tests (no server)

(ert-deftest nlprule-synonyms-candidates-groups-and-annotations ()
  (let ((candidates (nlprule-synonyms--candidates nlprule-synonyms-tests--answer)))
    ;; in order, a repeated form only once
    (should (equal candidates '("banqueta" "taburete" "asiento" "austeros" "gastadores")))
    (should (equal (mapcar (lambda (c) (nlprule-synonyms--group c nil)) candidates)
                   '("banco, sustantivo · acepción 1" "banco, sustantivo · acepción 1"
                     "banco, sustantivo · acepción 2" "ahorrativo, adjetivo"
                     "ahorrativo, adjetivo · antónimos")))
    (should (equal (mapcar #'nlprule-synonyms--annotate candidates)
                   '("  otro género" "  fig." nil "  austero" "  gastador")))))

(ert-deftest nlprule-synonyms-table-keeps-order ()
  (let* ((table (nlprule-synonyms--table '("zeta" "alfa")))
         (metadata (funcall table "" nil 'metadata)))
    (should (eq (alist-get 'display-sort-function (cdr metadata)) 'identity))
    (should (eq (alist-get 'group-function (cdr metadata)) 'nlprule-synonyms--group))
    (should (equal (all-completions "" table) '("zeta" "alfa")))))

(defmacro nlprule-synonyms-tests--with-answer (answer choice &rest body)
  "Run BODY with the server answering ANSWER and the user choosing CHOICE.
Binds `sent' to the (TEXT OFFSET) of the request."
  (declare (indent 2))
  `(let ((sent nil))
     (cl-letf (((symbol-function 'nlprule-synonyms--request)
                (lambda (text offset) (setq sent (list text offset)) ,answer))
               ((symbol-function 'completing-read)
                (lambda (&rest _) ,choice)))
       ,@body)))

(ert-deftest nlprule-synonyms-replaces-word ()
  (with-temp-buffer
    (insert "Otro párrafo.\n\nMe senté en un banco del parque.")
    (search-backward "anco")
    (nlprule-synonyms-tests--with-answer nlprule-synonyms-tests--answer "taburete"
      ;; the offsets of this answer are for another text: nothing is replaced
      (should-error (nlprule-synonyms) :type 'user-error)
      ;; the paragraph of the word, the offset of its start
      (should (equal sent '("\nMe senté en un banco del parque." 16)))))
  ;; the answer's offsets count from the start of the sent text
  (with-temp-buffer
    (insert "Me senté en un banco del parque.")
    (search-backward "banco")
    (nlprule-synonyms-tests--with-answer nlprule-synonyms-tests--answer "taburete"
      (nlprule-synonyms)
      (should (equal (buffer-string) "Me senté en un taburete del parque."))
      (should (looking-back "taburete" nil)))))

(ert-deftest nlprule-synonyms-read-only-copies ()
  (with-temp-buffer
    (insert "Me senté en un banco del parque.")
    (search-backward "banco")
    (setq buffer-read-only t)
    (let ((kill-ring nil))
      (nlprule-synonyms-tests--with-answer nlprule-synonyms-tests--answer "asiento"
        (nlprule-synonyms)
        (should (equal (car kill-ring) "asiento"))
        (should (equal (buffer-string) "Me senté en un banco del parque."))))))

(ert-deftest nlprule-synonyms-no-synonyms ()
  (with-temp-buffer
    (insert "Hola")
    (nlprule-synonyms-tests--with-answer
        '((word . "Hola") (start . 0) (end . 4) (readings)) "x"
      (should-error (nlprule-synonyms) :type 'user-error))))

;;; Integration tests (need the server)

(ert-deftest nlprule-synonyms-server-inflects-in-context ()
  (skip-unless (nlprule-synonyms-tests--server-up-p))
  (with-temp-buffer
    (insert "Una canción, un corazón.\n\nÉl lo notó: los años corrieron deprisa.")
    (search-backward "rieron")
    (let ((nlprule-complete-url nlprule-synonyms-tests--url)
          (offered nil))
      (cl-letf (((symbol-function 'completing-read)
                 (lambda (_prompt table &rest _)
                   (setq offered (all-completions "" table))
                   "anduvieron")))
        (nlprule-synonyms))
      (should (member "se apresuraron" offered))
      (should-not (member "hazaña" offered))
      (should (equal (buffer-string)
                     "Una canción, un corazón.\n\nÉl lo notó: los años anduvieron deprisa.")))))

(provide 'nlprule-synonyms-tests)
;;; nlprule-synonyms-tests.el ends here
