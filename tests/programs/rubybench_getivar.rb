# Adapted from ruby/ruby-bench benchmarks/getivar.rb (MIT, Copyright (c) 2020-present
# Shopify Inc.): one run without the harness, printing what it computes.

class GetivarBench
  def initialize
    @v0 = 1
    @v1 = 2
    @v2 = 3
    @levar = 1
  end

  def get_value_loop
    sum = 0

    # 1M
    i = 0
    while i < 1000000
      # 10 times to de-emphasize loop overhead
      sum += @levar
      sum += @levar
      sum += @levar
      sum += @levar
      sum += @levar
      sum += @levar
      sum += @levar
      sum += @levar
      sum += @levar
      sum += @levar
      i += 1
    end

    return sum
  end
end

OBJ = GetivarBench.new
puts OBJ.get_value_loop
