require_relative "require/block_lib"

twice do
  break
end

def early
  twice { return }
end

def nested
  twice { [1].each { return } }
end

class Runner
  def go
    twice { puts 1 }
  end
end
