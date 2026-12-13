MIXED = [1, 2.0]
EMPTY = [] #: Array[Integer]
AFTER = 5
NESTED = [[1]]
LATE = 6

def read_mixed
  MIXED
end

def read_empty
  EMPTY
end

def read_after
  AFTER
end

def read_nested
  NESTED
end

def read_late
  LATE
end

# Names the defs above, so their errors stay errors.
[:read_empty, :read_mixed, :read_nested].size
