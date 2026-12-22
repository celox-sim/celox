  // Insert into the two classes that randomize master requests. The sample
  // chooses one of twenty addresses. Keep the UVM randomization calls and
  // the slave's response logic in both runs.
  constraint fixed_burst {
    burst_length == 128;
    burst_size == 8;
    burst_type == TVIP_AXI_INCREMENTING_BURST;
    address[47:0] == 0;
    id == address[55:48];
  }

  function void post_randomize();
    foreach (data[i]) begin
      data[i] = 64'h1020_3040_5000_0000 + (address >> 48) * 256 + i;
      strobe[i] = 'hff;
    end
  endfunction
