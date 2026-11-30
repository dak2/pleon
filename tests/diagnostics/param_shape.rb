def opt_count(a)
  a
end

def kw_missing
  1
end

def kw_extra(k: 1)
  k
end

def kw_required(k: 1)
  k
end

def kw_optional(k:)
  k
end

def bad_default(a = "one")
  1
end

def opt(a = 1, b = 2, k: 3, r:)
  a
end

# Names the defs above, so their errors stay errors.
[:bad_default, :kw_extra, :kw_missing, :kw_optional, :kw_required, :opt, :opt_count].size
