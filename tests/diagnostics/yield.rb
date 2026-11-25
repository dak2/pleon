def no_block
  yield
end

def gives(n)
  x = yield n
  yield n, n
end

def counts
  yield(1) + 1
end

def again
  again { }
end

def ping
  pong { yield }
end

def pong
  ping { yield }
end

gives(1)
gives(1) { |a| puts a }
counts { |a| a > 0 }
no_block { }

# Names the defs above, so their errors stay errors.
[:again, :ping, :pong].size
